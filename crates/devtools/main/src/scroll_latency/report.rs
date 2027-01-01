//! Puts the two halves of a terminal's round trip together: what the window saw of a wheel or a key, and what
//! the process that holds the terminal saw.
//!
//! The clocks of the two may differ, so an input is paired by its place in the row, never by its time.

use indexmap::{IndexMap, IndexSet};
use kangentic_diagnostics::lag::round_trip_probe::{
    EventLoopDelaySummary, HostRoundTripEvent, HostRoundTripReading, HostRoundTripStage,
};
use kangentic_pty_output::buffer::manager::FLUSH_INTERVAL_MS;
use kangentic_shared_domain::js;
use kangentic_shared_domain::pty::RoundTripInput;
use kangentic_shared_types::Number;
use kangentic_ui_utils_text::terminal::scroll_latency_probe::RendererRoundTripStage;
use serde::{Deserialize, Serialize};

use crate::rounded_tenth;

/// A mouse report comes at most this long after the wheel that made it.
const WHEEL_MATCH_MS: f64 = 100.0;
/// A pause this long ends an answer.
const ANSWER_GAP_MS: f64 = 30.0;
/// A key that shows this late is one a person feels.
const SLOW_KEY_MS: f64 = 50.0;
/// A key this much older than the write did not cause it.
const KEY_MATCH_MS: f64 = 2000.0;
/// A frame that shows less or more than this much of an answer shows the old or the new screen whole.
const TORN_PAINT_SHARES: std::ops::RangeInclusive<f64> = 0.05..=0.95;
/// Two paints this close together are one frame.
const SAME_FRAME_MS: f64 = 4.0;
const LATE_FLUSH_MS: f64 = 20.0;

/// `RendererRoundTripReading` as the page hands it over. The type of the page can only be written.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowReading {
    pub time_origin: Option<f64>,
    pub events: Vec<WindowEvent>,
    pub dropped_events: Number,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowEvent {
    pub at: f64,
    pub session_id: String,
    pub stage: RendererRoundTripStage,
    pub chars: Option<f64>,
    pub input: Option<RoundTripInput>,
}

impl WindowEvent {
    fn chars(&self) -> f64 {
        self.chars.unwrap_or(0.0)
    }

    fn is_send(&self, input: RoundTripInput) -> bool {
        self.stage == RendererRoundTripStage::Send
            && self.input.unwrap_or(RoundTripInput::Mouse) == input
    }
}

/// How long something took, over all the times it was seen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LatencyStats {
    pub count: usize,
    pub p50_ms: Option<Number>,
    pub p95_ms: Option<Number>,
    pub p99_ms: Option<Number>,
    pub max_ms: Option<Number>,
    pub mean_ms: Option<Number>,
}

/// `latencyStats(values)`
#[must_use]
pub fn latency_stats(values: impl IntoIterator<Item = f64>) -> LatencyStats {
    let mut sorted: Vec<f64> = values.into_iter().collect();
    sorted.sort_by(f64::total_cmp);
    let Some(max) = sorted.last() else {
        return LatencyStats::default();
    };
    let percentile = |share: f64| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a part of a length"
        )]
        let place = (share * count(sorted.len())) as usize;
        sorted.get(place).unwrap_or(max)
    };
    let total: f64 = sorted.iter().sum();
    LatencyStats {
        count: sorted.len(),
        p50_ms: Some(rounded_tenth(*percentile(0.5))),
        p95_ms: Some(rounded_tenth(*percentile(0.95))),
        p99_ms: Some(rounded_tenth(*percentile(0.99))),
        max_ms: Some(rounded_tenth(*max)),
        mean_ms: Some(rounded_tenth(total / count(sorted.len()))),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageCounts {
    pub wheels: usize,
    pub reports: usize,
    pub sends: usize,
    pub unanswered_sends: usize,
    pub arrivals: usize,
    pub host_input_writes: usize,
    pub host_output_chunks: usize,
    pub host_flushes: usize,
}

/// How much of an answer came in its largest piece.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrameShare {
    pub median: Option<Number>,
    pub lowest: Option<Number>,
}

/// What the window saw.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowLatency {
    pub wheel_to_report: LatencyStats,
    pub send_to_first_arrival: LatencyStats,
    pub isolated_send_to_first_arrival: LatencyStats,
    pub arrival_to_parsed: LatencyStats,
    pub parsed_to_painted: LatencyStats,
    pub report_to_painted: LatencyStats,
    pub key_to_send: LatencyStats,
    pub key_to_painted: LatencyStats,
    pub slow_keys: usize,
    pub answer_arrivals: LatencyStats,
    pub frame_share: FrameShare,
    pub torn_paints: LatencyStats,
    pub torn_answer_share: Option<Number>,
}

/// What the process that holds the terminal saw.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostLatency {
    pub agent_response: LatencyStats,
    pub isolated_agent_response: LatencyStats,
    pub first_output_to_flush: LatencyStats,
    pub write_to_flush: LatencyStats,
    pub answer_chunks: LatencyStats,
    pub answer_spread: LatencyStats,
    pub answer_largest_gap: LatencyStats,
    pub answer_flushes: LatencyStats,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransportLegs {
    pub to_host: LatencyStats,
    pub to_renderer: LatencyStats,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Breakdown {
    pub transport: Option<Number>,
    pub agent: Option<Number>,
    pub host_flush_wait: Option<Number>,
    pub renderer_parse: Option<Number>,
    pub paint_wait: Option<Number>,
    pub report_to_painted: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScrollLatency {
    pub session_id: String,
    pub counts: StageCounts,
    pub renderer: WindowLatency,
    pub host: Option<HostLatency>,
    pub transport: Option<LatencyStats>,
    pub transport_legs: Option<TransportLegs>,
    pub kangentic_share: Option<LatencyStats>,
    pub pairing: String,
    pub breakdown_ms: Breakdown,
    pub summary: String,
}

/// All output of one session in the window, whether an input caused it or not.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOutputStream {
    pub session_id: String,
    pub host_flushes: usize,
    pub host_flush_chars: usize,
    pub host_pauses: usize,
    pub renderer_arrivals: usize,
    pub renderer_chars: Number,
    pub host_max_flush_gap_ms: Option<Number>,
    pub renderer_max_arrival_gap_ms: Option<Number>,
}

/// How late the timer that flushes output ran.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlushTimerLatency {
    pub requested_ms: i64,
    #[serde(flatten)]
    pub waited: LatencyStats,
    #[serde(rename = "firedAfter20MsShare")]
    pub fired_after_20_ms_share: Option<Number>,
    pub prompt_flushes: LatencyStats,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DroppedEvents {
    pub renderer: Number,
    pub host: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollLatencyReport {
    pub input: RoundTripInput,
    pub sessions: Vec<SessionScrollLatency>,
    pub streams: Vec<SessionOutputStream>,
    pub host_flush_timer: Option<FlushTimerLatency>,
    pub host_event_loop_delay: Option<EventLoopDelaySummary>,
    pub dropped_events: DroppedEvents,
}

fn thousandth(value: f64) -> Number {
    Number::new(js::round(value * 1000.0) / 1000.0)
}

fn count(items: usize) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a window holds at most 50,000 events"
    )]
    let count = items as f64;
    count
}

/// The first time that is `at` or later, or later than `at` when `strict`.
fn first_index_from(times: &[f64], at: f64, strict: bool) -> Option<usize> {
    let index = times.partition_point(|time| if strict { *time <= at } else { *time < at });
    (index < times.len()).then_some(index)
}

fn first_from(times: &[f64], at: f64) -> Option<f64> {
    first_index_from(times, at, false).map(|index| times[index])
}

fn last_at_or_before(times: &[f64], at: f64) -> Option<f64> {
    let after = first_index_from(times, at, true).unwrap_or(times.len());
    after.checked_sub(1).map(|index| times[index])
}

struct WindowStages<'a> {
    wheels: Vec<f64>,
    keys: Vec<f64>,
    reports: Vec<f64>,
    sends: Vec<f64>,
    arrivals: Vec<&'a WindowEvent>,
    arrival_times: Vec<f64>,
    parsed: Vec<f64>,
    painted: Vec<f64>,
}

impl<'a> WindowStages<'a> {
    fn of(events: &'a [WindowEvent], session_id: &str, input: RoundTripInput) -> Self {
        let own: Vec<&WindowEvent> = (events.iter())
            .filter(|event| event.session_id == session_id)
            .collect();
        let at = |stage| -> Vec<f64> {
            let of_stage = own.iter().filter(|event| event.stage == stage);
            of_stage.map(|event| event.at).collect()
        };
        let sends = own.iter().filter(|event| event.is_send(input));
        let arrivals = own
            .iter()
            .filter(|event| event.stage == RendererRoundTripStage::Arrive);
        Self {
            wheels: at(RendererRoundTripStage::Wheel),
            keys: at(RendererRoundTripStage::Key),
            reports: at(RendererRoundTripStage::Report),
            sends: sends.map(|event| event.at).collect(),
            arrivals: arrivals.copied().collect(),
            arrival_times: at(RendererRoundTripStage::Arrive),
            parsed: at(RendererRoundTripStage::Parsed),
            painted: at(RendererRoundTripStage::Painted),
        }
    }

    /// For each send, the key that caused it: the oldest that no send has taken yet.
    fn key_times_of_sends(&self) -> Vec<Option<f64>> {
        let mut keys = self.keys.iter().copied().peekable();
        let key_of = |send: &f64| {
            while keys.next_if(|key| *key < send - KEY_MATCH_MS).is_some() {}
            keys.next_if(|key| key <= send)
        };
        self.sends.iter().map(key_of).collect()
    }

    fn round_trips(&self) -> Vec<Option<WindowRoundTrip>> {
        let sends = self.sends.iter().zip(self.key_times_of_sends()).enumerate();
        sends
            .map(|(index, (send, key))| {
                self.round_trip(*send, key, self.sends.get(index + 1).copied())
            })
            .collect()
    }

    fn round_trip(
        &self,
        send_at: f64,
        key_at: Option<f64>,
        next_send: Option<f64>,
    ) -> Option<WindowRoundTrip> {
        let first = first_index_from(&self.arrival_times, send_at, true)?;
        let first_arrival = self.arrivals[first];
        // The answer is what comes until the next send or a pause, and its largest piece holds the frame.
        let mut frame = first_arrival;
        let mut answer = vec![first_arrival];
        let mut last_arrival_at = first_arrival.at;
        for arrival in &self.arrivals[first + 1..] {
            if next_send.is_some_and(|next| arrival.at > next)
                || arrival.at - last_arrival_at > ANSWER_GAP_MS
            {
                break;
            }
            last_arrival_at = arrival.at;
            answer.push(arrival);
            if arrival.chars() > frame.chars() {
                frame = arrival;
            }
        }
        let answer_chars: f64 = answer.iter().map(|arrival| arrival.chars()).sum();
        let parsed = first_from(&self.parsed, frame.at);
        let painted = parsed.and_then(|parsed| first_from(&self.painted, parsed));
        Some(WindowRoundTrip {
            send_at,
            first_arrival_at: first_arrival.at,
            send_to_first_arrival: first_arrival.at - send_at,
            isolated: next_send.is_none_or(|next| next > first_arrival.at),
            arrival_to_parsed: parsed.map(|parsed| parsed - frame.at),
            parsed_to_painted: painted
                .zip(parsed)
                .map(|(painted, parsed)| painted - parsed),
            report_to_painted: painted.map(|painted| painted - send_at),
            key_to_send: key_at.map(|key| send_at - key),
            key_to_painted: key_at.zip(painted).map(|(key, painted)| painted - key),
            answer_arrivals: answer.len(),
            frame_share: if answer_chars > 0.0 {
                frame.chars() / answer_chars
            } else {
                1.0
            },
            torn_paints: self.torn_paints(&answer, answer_chars),
        })
    }

    /// The frames that were painted while only a part of the answer had come.
    fn torn_paints(&self, answer: &[&WindowEvent], answer_chars: f64) -> usize {
        let ([first, .., last], true) = (answer, answer_chars != 0.0) else {
            return 0;
        };
        let Some(first_paint) = first_index_from(&self.painted, first.at, true) else {
            return 0;
        };
        let (mut torn, mut last_torn_at) = (0, f64::NEG_INFINITY);
        for painted_at in self.painted[first_paint..]
            .iter()
            .take_while(|at| **at < last.at)
        {
            let came = answer.iter().take_while(|arrival| arrival.at < *painted_at);
            let share = came.map(|arrival| arrival.chars()).sum::<f64>() / answer_chars;
            if TORN_PAINT_SHARES.contains(&share) && painted_at - last_torn_at > SAME_FRAME_MS {
                torn += 1;
                last_torn_at = *painted_at;
            }
        }
        torn
    }
}

/// One input the window sent, and its answer.
struct WindowRoundTrip {
    send_at: f64,
    first_arrival_at: f64,
    send_to_first_arrival: f64,
    /// Answered before the next input left.
    isolated: bool,
    arrival_to_parsed: Option<f64>,
    parsed_to_painted: Option<f64>,
    report_to_painted: Option<f64>,
    key_to_send: Option<f64>,
    key_to_painted: Option<f64>,
    answer_arrivals: usize,
    frame_share: f64,
    torn_paints: usize,
}

/// One input the host wrote, and its answer.
struct HostRoundTrip {
    written_at: f64,
    first_output_at: f64,
    flushed_at: Option<f64>,
    isolated: bool,
    answer_chunks: usize,
    answer_spread: f64,
    answer_largest_gap: f64,
    answer_flushes: Option<usize>,
}

impl HostRoundTrip {
    fn agent_response(&self) -> f64 {
        self.first_output_at - self.written_at
    }

    fn write_to_flush(&self) -> Option<f64> {
        self.flushed_at.map(|flushed| flushed - self.written_at)
    }
}

struct HostSide {
    input_writes: usize,
    output_chunks: usize,
    flushes: usize,
    trips: Vec<Option<HostRoundTrip>>,
}

fn is_input_write(event: &HostRoundTripEvent, input: RoundTripInput) -> bool {
    let is_input = match input {
        RoundTripInput::Mouse => event.mouse,
        RoundTripInput::Key => event.key,
    };
    event.stage == HostRoundTripStage::Write && is_input == Some(true)
}

impl HostSide {
    fn of(events: &[HostRoundTripEvent], session_id: &str, input: RoundTripInput) -> Self {
        let times = |is_it: &dyn Fn(&HostRoundTripEvent) -> bool| -> Vec<f64> {
            let own = events.iter().filter(|event| event.session_id == session_id);
            own.filter(|event| is_it(event))
                .map(|event| event.at.get())
                .collect()
        };
        let writes = times(&|event| is_input_write(event, input));
        let output = times(&|event| event.stage == HostRoundTripStage::Data);
        let flushes = times(&|event| event.stage == HostRoundTripStage::Flush);
        let trips = writes.iter().enumerate().map(|(index, written_at)| {
            Self::round_trip(
                *written_at,
                writes.get(index + 1).copied(),
                &output,
                &flushes,
            )
        });
        Self {
            input_writes: writes.len(),
            output_chunks: output.len(),
            flushes: flushes.len(),
            trips: trips.collect(),
        }
    }

    fn round_trip(
        written_at: f64,
        next_write: Option<f64>,
        output: &[f64],
        flushes: &[f64],
    ) -> Option<HostRoundTrip> {
        let first = first_index_from(output, written_at, true)?;
        let first_output_at = output[first];
        let (mut last_chunk, mut largest_gap, mut chunks) = (first_output_at, 0.0_f64, 1);
        for chunk in &output[first + 1..] {
            if next_write.is_some_and(|next| *chunk > next) || chunk - last_chunk > ANSWER_GAP_MS {
                break;
            }
            largest_gap = largest_gap.max(chunk - last_chunk);
            last_chunk = *chunk;
            chunks += 1;
        }
        let first_flush = first_index_from(flushes, first_output_at, false);
        let last_flush = first_index_from(flushes, last_chunk, false);
        Some(HostRoundTrip {
            written_at,
            first_output_at,
            flushed_at: first_flush.map(|index| flushes[index]),
            isolated: next_write.is_none_or(|next| next > first_output_at),
            answer_chunks: chunks,
            answer_spread: last_chunk - first_output_at,
            answer_largest_gap: largest_gap,
            answer_flushes: first_flush
                .zip(last_flush)
                .map(|(first, last)| last - first + 1),
        })
    }

    fn answered(&self) -> impl Iterator<Item = &HostRoundTrip> {
        self.trips.iter().flatten()
    }

    fn latency(&self) -> HostLatency {
        let isolated = || self.answered().filter(|trip| trip.isolated);
        HostLatency {
            agent_response: latency_stats(self.answered().map(HostRoundTrip::agent_response)),
            isolated_agent_response: latency_stats(isolated().map(HostRoundTrip::agent_response)),
            first_output_to_flush: latency_stats(self.answered().filter_map(|trip| {
                trip.flushed_at
                    .map(|flushed| flushed - trip.first_output_at)
            })),
            write_to_flush: latency_stats(
                self.answered().filter_map(HostRoundTrip::write_to_flush),
            ),
            answer_chunks: latency_stats(isolated().map(|trip| count(trip.answer_chunks))),
            answer_spread: latency_stats(isolated().map(|trip| trip.answer_spread)),
            answer_largest_gap: latency_stats(isolated().map(|trip| trip.answer_largest_gap)),
            answer_flushes: latency_stats(
                isolated().filter_map(|trip| trip.answer_flushes.map(count)),
            ),
        }
    }
}

fn max_gap(mut times: Vec<f64>) -> Option<Number> {
    times.sort_by(f64::total_cmp);
    let gaps = times.windows(2).map(|pair| pair[1] - pair[0]);
    gaps.reduce(f64::max).map(rounded_tenth)
}

#[derive(Default)]
struct Stream {
    flush_times: Vec<f64>,
    flush_chars: usize,
    pauses: usize,
    arrival_times: Vec<f64>,
    arrival_chars: f64,
}

fn output_streams(
    window: &WindowReading,
    host: Option<&HostRoundTripReading>,
) -> Vec<SessionOutputStream> {
    let mut streams: IndexMap<&str, Stream> = IndexMap::new();
    for event in host.iter().flat_map(|host| &host.events) {
        match event.stage {
            HostRoundTripStage::Flush => {
                let stream = streams.entry(&event.session_id).or_default();
                stream.flush_times.push(event.at.get());
                stream.flush_chars += event.chars;
            }
            HostRoundTripStage::Pause => streams.entry(&event.session_id).or_default().pauses += 1,
            HostRoundTripStage::Write | HostRoundTripStage::Data => {}
        }
    }
    for event in &window.events {
        if event.stage == RendererRoundTripStage::Arrive {
            let stream = streams.entry(&event.session_id).or_default();
            stream.arrival_times.push(event.at);
            stream.arrival_chars += event.chars();
        }
    }
    let mut streams: Vec<SessionOutputStream> = (streams.into_iter())
        .map(|(session_id, stream)| SessionOutputStream {
            session_id: session_id.to_owned(),
            host_flushes: stream.flush_times.len(),
            host_flush_chars: stream.flush_chars,
            host_pauses: stream.pauses,
            renderer_arrivals: stream.arrival_times.len(),
            renderer_chars: Number::new(stream.arrival_chars),
            host_max_flush_gap_ms: max_gap(stream.flush_times),
            renderer_max_arrival_gap_ms: max_gap(stream.arrival_times),
        })
        .collect();
    streams.sort_by_key(|stream| std::cmp::Reverse(stream.host_flushes));
    streams
}

fn window_latency(stages: &WindowStages<'_>, trips: &[Option<WindowRoundTrip>]) -> WindowLatency {
    let answered = || trips.iter().flatten();
    let stats =
        |leg: fn(&WindowRoundTrip) -> Option<f64>| latency_stats(answered().filter_map(leg));
    let wheel_to_report = stages.reports.iter().filter_map(|report| {
        let waited = report - last_at_or_before(&stages.wheels, *report)?;
        (waited <= WHEEL_MATCH_MS).then_some(waited)
    });
    let mut shares: Vec<f64> = answered().map(|trip| trip.frame_share).collect();
    shares.sort_by(f64::total_cmp);
    let torn = answered().filter(|trip| trip.torn_paints > 0).count();
    let key_waits = answered().filter_map(|trip| trip.key_to_painted);
    WindowLatency {
        wheel_to_report: latency_stats(wheel_to_report),
        send_to_first_arrival: stats(|trip| Some(trip.send_to_first_arrival)),
        isolated_send_to_first_arrival: stats(|trip| {
            trip.isolated.then_some(trip.send_to_first_arrival)
        }),
        arrival_to_parsed: stats(|trip| trip.arrival_to_parsed),
        parsed_to_painted: stats(|trip| trip.parsed_to_painted),
        report_to_painted: stats(|trip| trip.report_to_painted),
        key_to_send: stats(|trip| trip.key_to_send),
        key_to_painted: stats(|trip| trip.key_to_painted),
        slow_keys: key_waits.filter(|wait| *wait >= SLOW_KEY_MS).count(),
        answer_arrivals: stats(|trip| Some(count(trip.answer_arrivals))),
        frame_share: FrameShare {
            median: shares.get(shares.len() / 2).copied().map(thousandth),
            lowest: shares.first().copied().map(thousandth),
        },
        torn_paints: stats(|trip| Some(count(trip.torn_paints))),
        torn_answer_share: (!shares.is_empty())
            .then(|| thousandth(count(torn) / count(shares.len()))),
    }
}

/// What the two sides say about the same inputs.
struct Paired {
    transport: LatencyStats,
    legs: Option<TransportLegs>,
    share: LatencyStats,
    pairing: String,
}

/// `clock_offset` turns a time of the host into one of the window, when both say where their clocks start.
fn pair(
    window: &[Option<WindowRoundTrip>],
    host: &[Option<HostRoundTrip>],
    clock_offset: Option<f64>,
) -> Paired {
    let (mut differences, mut shares) = (Vec::new(), Vec::new());
    let (mut to_host, mut to_renderer) = (Vec::new(), Vec::new());
    let mut inconsistent = 0;
    for (sent, written) in window.iter().zip(host) {
        let (Some(sent), Some(written)) = (sent, written) else {
            continue;
        };
        let (Some(write_to_flush), Some(flushed_at)) =
            (written.write_to_flush(), written.flushed_at)
        else {
            continue;
        };
        let difference = sent.send_to_first_arrival - write_to_flush;
        if difference < 0.0 {
            inconsistent += 1;
            continue;
        }
        differences.push(difference);
        if let Some(offset) = clock_offset {
            to_host.push(written.written_at + offset - sent.send_at);
            to_renderer.push(sent.first_arrival_at - (flushed_at + offset));
        }
        shares.extend(
            sent.report_to_painted
                .map(|painted| painted - written.agent_response()),
        );
    }
    Paired {
        transport: latency_stats(differences),
        legs: (!to_host.is_empty()).then(|| TransportLegs {
            to_host: latency_stats(to_host),
            to_renderer: latency_stats(to_renderer),
        }),
        share: latency_stats(shares),
        pairing: match inconsistent {
            0 => "paired".to_owned(),
            dropped => format!("paired, {dropped} pairs answered by different output dropped"),
        },
    }
}

/// A number in a sentence. JavaScript writes a missing one as `null`.
fn said(value: Option<Number>) -> String {
    value.map_or_else(|| "null".to_owned(), |value| value.to_string())
}

fn describe(
    session_id: &str,
    breakdown: &Breakdown,
    share: Option<&LatencyStats>,
    key: &LatencyStats,
) -> String {
    let name = js::first_units(session_id, 8);
    let Some(total) = breakdown.report_to_painted else {
        return format!("{name}: no input was answered and painted in the window.");
    };
    let legs = [
        ("transport", breakdown.transport),
        ("host flush wait", breakdown.host_flush_wait),
        ("parse", breakdown.renderer_parse),
        ("paint wait", breakdown.paint_wait),
    ];
    let legs = legs.map(|(name, value)| value.map(|value| format!("{name} {value}")));
    let legs = legs.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let agent = match breakdown.agent {
        None => "agent unmeasured".to_owned(),
        Some(agent) => format!("agent {agent} ms"),
    };
    let kangentic = match share.and_then(|share| share.p50_ms.map(|median| (median, share))) {
        None => "Kangentic unmeasured (no host pairing)".to_owned(),
        Some((median, share)) => {
            let (p95, p99) = (said(share.p95_ms), said(share.p99_ms));
            format!("Kangentic {median} ms (p95 {p95}, p99 {p99})")
        }
    };
    let key = match key.count {
        0 => String::new(),
        _ => format!(
            " Key to paint, from the key's own event time: p50 {}, p99 {}, max {} ms.",
            said(key.p50_ms),
            said(key.p99_ms),
            said(key.max_ms),
        ),
    };
    format!(
        "{name}: median input-to-paint {total} ms; {agent}; {kangentic}, taken per input as input-to-paint \
         minus that input's agent answer. Leg medians: {legs}.{key}"
    )
}

fn session_latency(
    window: &WindowReading,
    host: Option<&HostRoundTripReading>,
    session_id: &str,
    input: RoundTripInput,
) -> SessionScrollLatency {
    let stages = WindowStages::of(&window.events, session_id, input);
    let trips = stages.round_trips();
    let side = host.map(|host| HostSide::of(&host.events, session_id, input));
    let clock_offset = host.and_then(|host| Some(host.time_origin?.get() - window.time_origin?));
    let (paired, pairing) = match &side {
        None => (None, "no host reading".to_owned()),
        Some(side) if side.input_writes != stages.sends.len() => {
            let (sent, written) = (stages.sends.len(), side.input_writes);
            let pairing =
                format!("unpaired: the renderer sent {sent} inputs and the host wrote {written}");
            (None, pairing)
        }
        Some(side) => {
            let paired = pair(&trips, &side.trips, clock_offset);
            let pairing = paired.pairing.clone();
            (Some(paired), pairing)
        }
    };
    let host = side.as_ref().map(HostSide::latency);
    let renderer = window_latency(&stages, &trips);
    let breakdown_ms = Breakdown {
        transport: paired.as_ref().and_then(|paired| paired.transport.p50_ms),
        agent: (host.as_ref()).and_then(|host| {
            host.isolated_agent_response
                .p50_ms
                .or(host.agent_response.p50_ms)
        }),
        host_flush_wait: host
            .as_ref()
            .and_then(|host| host.first_output_to_flush.p50_ms),
        renderer_parse: renderer.arrival_to_parsed.p50_ms,
        paint_wait: renderer.parsed_to_painted.p50_ms,
        report_to_painted: renderer.report_to_painted.p50_ms,
    };
    let kangentic_share = paired.as_ref().map(|paired| paired.share);
    SessionScrollLatency {
        session_id: session_id.to_owned(),
        counts: StageCounts {
            wheels: stages.wheels.len(),
            reports: stages.reports.len(),
            sends: stages.sends.len(),
            unanswered_sends: trips.iter().filter(|trip| trip.is_none()).count(),
            arrivals: stages.arrivals.len(),
            host_input_writes: side.as_ref().map_or(0, |side| side.input_writes),
            host_output_chunks: side.as_ref().map_or(0, |side| side.output_chunks),
            host_flushes: side.as_ref().map_or(0, |side| side.flushes),
        },
        summary: describe(
            session_id,
            &breakdown_ms,
            kangentic_share.as_ref(),
            &renderer.key_to_painted,
        ),
        renderer,
        host,
        transport: paired.as_ref().map(|paired| paired.transport),
        kangentic_share,
        transport_legs: paired.and_then(|paired| paired.legs),
        pairing,
        breakdown_ms,
    }
}

fn flush_timer(host: &HostRoundTripReading) -> FlushTimerLatency {
    let waited = |is_prompt: bool| {
        let samples = host.flush_timers.iter();
        samples
            .filter(move |sample| match is_prompt {
                true => sample.requested_ms == 0.0,
                false => sample.requested_ms > 0.0,
            })
            .map(|sample| sample.actual_ms.get())
    };
    let timers = waited(false).count();
    let late = waited(false)
        .filter(|waited| *waited > LATE_FLUSH_MS)
        .count();
    FlushTimerLatency {
        requested_ms: FLUSH_INTERVAL_MS,
        waited: latency_stats(waited(false)),
        fired_after_20_ms_share: (timers > 0).then(|| rounded_tenth(count(late) / count(timers))),
        prompt_flushes: latency_stats(waited(true)),
    }
}

/// `buildScrollLatencyReport(renderer, host, sessionId, input)`: with no session, every one that had an input.
#[must_use]
pub fn build_scroll_latency_report(
    window: &WindowReading,
    host: Option<&HostRoundTripReading>,
    session_id: Option<&str>,
    input: RoundTripInput,
) -> ScrollLatencyReport {
    let targets: IndexSet<&str> = match session_id {
        Some(session_id) => IndexSet::from([session_id]),
        None => {
            let sent = window.events.iter().filter(|event| event.is_send(input));
            let written = host.iter().flat_map(|host| &host.events);
            let written = written.filter(|event| is_input_write(event, input));
            (sent.map(|event| &*event.session_id))
                .chain(written.map(|event| &*event.session_id))
                .collect()
        }
    };
    let sessions = (targets.into_iter()).map(|target| session_latency(window, host, target, input));
    ScrollLatencyReport {
        input,
        sessions: sessions.collect(),
        streams: output_streams(window, host),
        host_flush_timer: host.map(flush_timer),
        host_event_loop_delay: host.and_then(|host| host.event_loop_delay.clone()),
        dropped_events: DroppedEvents {
            renderer: window.dropped_events,
            host: host.map_or(0, |host| host.dropped_events),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(send_to_first_arrival: f64) -> WindowRoundTrip {
        WindowRoundTrip {
            send_at: 0.0,
            first_arrival_at: send_to_first_arrival,
            send_to_first_arrival,
            isolated: true,
            arrival_to_parsed: None,
            parsed_to_painted: None,
            report_to_painted: None,
            key_to_send: None,
            key_to_painted: None,
            answer_arrivals: 1,
            frame_share: 1.0,
            torn_paints: 0,
        }
    }

    fn written() -> HostRoundTrip {
        HostRoundTrip {
            written_at: 0.0,
            first_output_at: 1.0,
            flushed_at: Some(2.0),
            isolated: true,
            answer_chunks: 1,
            answer_spread: 0.0,
            answer_largest_gap: 0.0,
            answer_flushes: None,
        }
    }

    /// An input that one side saw no answer to has nothing to be compared with, as in the original.
    #[test]
    fn leaves_an_input_that_one_side_did_not_answer_out_of_the_pairs() {
        let window = [None, Some(sent(9.0)), Some(sent(7.0))];
        let host = [Some(written()), None, Some(written())];
        let paired = pair(&window, &host, None);
        assert_eq!(paired.transport.count, 1);
        assert_eq!(paired.transport.p50_ms, Some(Number::new(5.0)));
        assert_eq!(paired.pairing, "paired");
    }
}
