//! Ten panes for ten minutes, shown for the first half and hidden for the second. Or as asked for:
//! `soak <minutes> <half|shown|hidden> <panes>`.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use kangentic_browser_pane::{ProcessKind, Rect, still_picture};
use serde_json::json;

use crate::desktop::{self, Usage};
use crate::rig::{LIMIT, Outcome, Rig, Tab, timed};

struct Sample {
    at: Instant,
    kinds: BTreeMap<ProcessKind, (usize, Usage)>,
    /// Processor time of each process, so one that ended does not count backwards.
    processor: HashMap<u32, Duration>,
}

async fn sample(rig: &Rig) -> Outcome<Sample> {
    let mut sample = Sample {
        at: Instant::now(),
        kinds: BTreeMap::new(),
        processor: HashMap::new(),
    };
    for process in rig.panes.processes().await? {
        let Some(usage) = desktop::usage(process.id) else {
            continue;
        };
        let (count, sum) = sample.kinds.entry(process.kind).or_default();
        *count += 1;
        sum.private += usage.private;
        sum.working_set += usage.working_set;
        sample.processor.insert(process.id, usage.processor);
    }
    Ok(sample)
}

impl Sample {
    fn megabytes(&self, of: impl Fn(&Usage) -> usize) -> usize {
        self.kinds
            .values()
            .map(|(_, usage)| of(usage))
            .sum::<usize>()
            / 1_000_000
    }

    /// Percent of one processor core used since `before`.
    fn processor_since(&self, before: &Self) -> f64 {
        let used: Duration = self
            .processor
            .iter()
            .map(|(id, now)| {
                now.saturating_sub(before.processor.get(id).copied().unwrap_or_default())
            })
            .sum();
        used.as_secs_f64() / (self.at - before.at).as_secs_f64() * 100.0
    }

    fn by_kind(&self) -> String {
        let kinds = self.kinds.iter().map(|(kind, (count, usage))| {
            format!(
                "{kind:?} {count} x, {} MB private",
                usage.private / 1_000_000
            )
        });
        kinds.collect::<Vec<_>>().join("; ")
    }
}

pub async fn run(rig: &Rig) -> Outcome {
    let mut asked = std::env::args().skip(2);
    let minutes: f64 = asked.next().map_or(Ok(10.0), |minutes| minutes.parse())?;
    let shown_for = match asked.next().as_deref() {
        None | Some("half") => 0.5,
        Some("shown") => 1.0,
        Some("hidden") => 0.0,
        Some(other) => return Err(format!("half, shown or hidden, not {other}").into()),
    };
    let panes: i32 = asked.next().map_or(Ok(10), |panes| panes.parse())?;
    if panes < 1 || !(0.0..=600.0).contains(&minutes) {
        return Err("at least one pane, and 0 to 600 minutes".into());
    }
    let own_before = desktop::usage(std::process::id()).unwrap_or_default();
    let (tabs, opening) = timed(open_panes(rig, panes)).await;
    let tabs = tabs?;
    rig.note(
        "milliseconds to open and load the panes",
        format!("{opening:.0}"),
    );
    if shown_for == 0.0 {
        for tab in &tabs {
            tab.pane.hide().await?;
        }
    }
    tokio::time::sleep(Duration::from_secs(5)).await;

    let started = Instant::now();
    let end = started + Duration::from_secs_f64(minutes * 60.0);
    let hide_at = started + Duration::from_secs_f64(minutes * 60.0 * shown_for);
    let is_switched = shown_for == 0.5;
    let first = sample(rig).await?;
    println!(
        "time    panes   private MB  working set MB  processor %  slowest answer ms  picture ms"
    );
    println!(
        "0:00    {}  {:>10}  {:>14}",
        if shown_for == 0.0 { "hidden" } else { "shown " },
        first.megabytes(|usage| usage.private),
        first.megabytes(|usage| usage.working_set)
    );
    println!("        {}", first.by_kind());
    let mut before = sample(rig).await?;
    let mut most = 0;
    let mut shown_end = None;
    let mut slowest_of_all: f64 = 0.0;
    while Instant::now() < end {
        tokio::time::sleep(Duration::from_secs(30).min(end - Instant::now())).await;
        let now = sample(rig).await?;
        let mut slowest: f64 = 0.0;
        for tab in &tabs {
            let (ticks, milliseconds) = timed(tab.eval("ticks")).await;
            ticks?;
            slowest = slowest.max(milliseconds);
        }
        let (picture, picture_time) = timed(still_picture(&*tabs[0].pane, LIMIT)).await;
        picture?;
        slowest_of_all = slowest_of_all.max(slowest).max(picture_time);
        let seconds = started.elapsed().as_secs();
        println!(
            "{}:{:02}    {}  {:>10}  {:>14}  {:>11.1}  {slowest:>17.1}  {picture_time:>10.1}",
            seconds / 60,
            seconds % 60,
            if Instant::now() < hide_at || shown_for == 1.0 {
                "shown "
            } else {
                "hidden"
            },
            now.megabytes(|usage| usage.private),
            now.megabytes(|usage| usage.working_set),
            now.processor_since(&before),
        );
        most = most.max(now.megabytes(|usage| usage.private));
        before = now;
        if is_switched && shown_end.is_none() && Instant::now() >= hide_at {
            for tab in &tabs {
                tab.pane.hide().await?;
            }
            shown_end = Some(sample(rig).await?);
            before = sample(rig).await?;
        }
    }
    let last = sample(rig).await?;
    println!("        {}", last.by_kind());
    rig.note("the first page at the end", page_holds(&tabs[0]).await?);
    for tab in &tabs {
        tab.send(None, "HeapProfiler.collectGarbage", json!({}))
            .await?;
    }
    tokio::time::sleep(Duration::from_secs(5)).await;
    let collected = sample(rig).await?;
    rig.note(
        "the first page after a collection",
        page_holds(&tabs[0]).await?,
    );
    if let Some(middle) = &shown_end {
        rig.note(
            "processor while shown, percent of one core",
            format!("{:.1}", middle.processor_since(&first)),
        );
        rig.note(
            "processor while hidden, percent of one core",
            format!("{:.1}", last.processor_since(middle)),
        );
    }
    let own_after = desktop::usage(std::process::id()).unwrap_or_default();
    rig.note(
        "the app's own process, private MB before and after",
        format!(
            "{} and {}",
            own_before.private / 1_000_000,
            own_after.private / 1_000_000
        ),
    );
    // A page's process holds on to memory it no longer needs, so what counts is what a collection leaves.
    let start = first.megabytes(|usage| usage.private);
    let left = collected.megabytes(|usage| usage.private);
    rig.check(
        "the pages give their memory back when told to",
        left * 10 < start * 11,
        format!("{start} MB at the start, {most} MB at most, {left} MB after a collection"),
    );
    rig.check(
        "every pane answered all the way",
        slowest_of_all < 1000.0,
        format!("slowest {slowest_of_all:.0} ms"),
    );
    let failures = tabs
        .iter()
        .filter(|tab| tab.pane.state().is_crashed || tab.pane.state().is_closed)
        .count();
    rig.check("no pane was lost", failures == 0, "");
    Ok(())
}

/// What the first page holds, to tell its script and elements from memory the browser keeps for it.
async fn page_holds(tab: &Tab) -> Outcome<String> {
    tab.send(None, "Performance.enable", json!({})).await?;
    let answer = tab.send(None, "Performance.getMetrics", json!({})).await?;
    let metric = |name: &str| {
        let metrics = answer["metrics"].as_array().into_iter().flatten();
        metrics
            .filter(|metric| metric["name"] == name)
            .find_map(|metric| metric["value"].as_f64())
            .unwrap_or_default()
    };
    Ok(format!(
        "script heap {:.1} of {:.1} MB, {} nodes, {} layout objects",
        metric("JSHeapUsedSize") / 1e6,
        metric("JSHeapTotalSize") / 1e6,
        metric("Nodes"),
        metric("LayoutObjects"),
    ))
}

async fn open_panes(rig: &Rig, panes: i32) -> Outcome<Vec<Tab>> {
    let mut tabs = Vec::new();
    for index in 0..panes {
        let bounds = Rect::new(10 + index % 5 * 188, 50 + index / 5 * 290, 180, 280);
        let profile = format!("kng-{:032x}-{:032x}", 1, index + 1);
        tabs.push(rig.open(&profile, bounds, "/busy").await?);
    }
    Ok(tabs)
}
