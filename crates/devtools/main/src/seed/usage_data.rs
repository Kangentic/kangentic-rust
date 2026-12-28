//! Weeks of made-up sessions and turns in every project, for the statistics.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use jiff::Timestamp;
use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use kangentic_db_repositories::{
    RecordSessionUsageInput, UsageHistoryGitStatsInput, UsageHistoryRepository,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{DevSeedUsageDataResult, Number, TranscriptTurnUsage};

use super::{Chance, SeedError, SeededTurn, SeededTurns, Seeds, refused};
use crate::app_data::AppData;
use crate::{blocking, iso_string};

const MINUTE_MS: i64 = 60_000;

struct Profile {
    agent: &'static str,
    model: Option<(&'static str, &'static str)>,
    cost_per_million: f64,
    weight: f64,
    efforts: &'static [Option<&'static str>],
}

#[rustfmt::skip]
const PROFILES: [Profile; 5] = [
    Profile { agent: "claude", model: Some(("claude-opus-4-8", "Opus 4.8")), cost_per_million: 45.0, weight: 0.5, efforts: &[Some("high"), Some("max"), None] },
    Profile { agent: "claude", model: Some(("claude-sonnet-5", "Sonnet 5")), cost_per_million: 12.0, weight: 0.2, efforts: &[Some("medium"), None] },
    Profile { agent: "codex", model: Some(("gpt-5.2-codex", "GPT-5.2 Codex")), cost_per_million: 15.0, weight: 0.15, efforts: &[Some("high"), Some("medium")] },
    Profile { agent: "gemini", model: Some(("gemini-3-pro", "Gemini 3 Pro")), cost_per_million: 10.0, weight: 0.1, efforts: &[None] },
    Profile { agent: "aider", model: None, cost_per_million: 0.0, weight: 0.05, efforts: &[None] },
];

/// `Math.floor(value)` of a small number that is not below zero.
#[expect(clippy::cast_possible_truncation, reason = "far below 2^53")]
fn floor(value: f64) -> i64 {
    value.floor() as i64
}

/// `Math.floor(Math.random() * below)`
fn up_to(chance: &dyn Chance, below: i64) -> i64 {
    floor(chance.next() * Number::from(below).get())
}

fn pick_profile(chance: &dyn Chance) -> &'static Profile {
    let roll = chance.next();
    let mut cumulative = 0.0;
    let [first, ..] = &PROFILES;
    let chosen = PROFILES.iter().find(|profile| {
        cumulative += profile.weight;
        roll <= cumulative
    });
    chosen.unwrap_or(first)
}

fn pick_effort(profile: &Profile, chance: &dyn Chance) -> Option<&'static str> {
    let index = up_to(
        chance,
        i64::try_from(profile.efforts.len()).unwrap_or_default(),
    );
    let index = usize::try_from(index).unwrap_or_default();
    profile.efforts.get(index).copied().flatten()
}

/// What the runs of all projects share.
#[derive(Clone)]
struct Run {
    app: AppData,
    chance: Arc<dyn Chance>,
    time_zone: TimeZone,
    days: i64,
    index: u32,
    now_ms: i64,
}

#[derive(Default)]
struct Seeded {
    sessions: usize,
    turns: usize,
    ledger: Vec<SeededTurns>,
}

impl Seeds {
    /// `seedUsageData(context, days)`: each project in the list has half as much as the one before it, down to a
    /// fifth of the first.
    ///
    /// # Errors
    /// When there is no project, or a database or the index fails.
    pub async fn usage_data(&self, days: Number) -> Result<DevSeedUsageDataResult, SeedError> {
        let parts = self.parts.clones.parts();
        let app = parts.app.clone();
        let projects = blocking(move || app.with_projects(|projects| projects.list())).await?;
        if projects.is_empty() {
            return Err(refused("No registered projects to seed usage data into"));
        }
        let run = Run {
            app: parts.app.clone(),
            chance: Arc::clone(&self.parts.chance),
            time_zone: self.parts.time_zone.clone(),
            days: days.as_i64().unwrap_or_default(),
            index: self.usage_runs.fetch_add(1, Ordering::Relaxed) + 1,
            now_ms: parts.clock.now_ms(),
        };
        let (mut sessions, mut turns, mut volume) = (0, 0, 1.0_f64);
        for project in &projects {
            let (run, project_id, scale) = (run.clone(), project.id.clone(), volume.max(0.2));
            let seeded = blocking(move || run.seed(&project_id, scale)).await?;
            let index = &self.parts.index;
            index.record_turns(&project.id, seeded.ledger).await?;
            sessions += seeded.sessions;
            turns += seeded.turns;
            volume /= 2.0;
        }
        Ok(DevSeedUsageDataResult {
            sessions: sessions.into(),
            turns: turns.into(),
            days,
            projects: projects.len().into(),
        })
    }
}

impl Run {
    /// `new Date(year, month, day, hour, minute).getTime()`
    fn local_ms(&self, day: Date, time: Time) -> Result<i64, SeedError> {
        let local = self.time_zone.to_timestamp(day.to_datetime(time))?;
        Ok(local.as_millisecond())
    }

    /// `seedOneProject(...)`. Chance is asked in the order of the original.
    fn seed(&self, project_id: &str, volume_scale: f64) -> Result<Seeded, SeedError> {
        let chance = &*self.chance;
        let database = self.app.databases.project(project_id)?;
        let history = UsageHistoryRepository::new(&database, &*self.app.stamps);
        let now = Timestamp::from_millisecond(self.now_ms)?;
        let today = self.time_zone.to_datetime(now).date();
        let short_id = js::first_units(project_id, 8);
        let mut seeded = Seeded::default();
        for day_offset in (0..self.days).rev() {
            let day = today.checked_sub(jiff::Span::new().try_days(day_offset)?)?;
            let is_weekend = matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday);
            let roll = chance.next();
            if day_offset > 0 && roll < 0.12 {
                continue;
            }
            let spike = if roll > 0.92 { 3.0 } else { 1.0 };
            let usual = if is_weekend { 2.0 } else { 5.0 };
            let sessions = usual * (0.5 + chance.next()) * volume_scale * spike;
            let sessions = floor(js::round(sessions)).max(1);
            for index in 0..sessions {
                let profile = pick_profile(chance);
                let is_running = day_offset == 0 && index == sessions - 1;
                let start_ms = self.start(day, day_offset == 0, is_running)?;
                if start_ms > self.now_ms {
                    continue;
                }
                let id = format!(
                    "dev-seed-usage-{short_id}-{}-{day_offset}-{}",
                    self.index, seeded.sessions
                );
                seeded.sessions += 1;
                self.session(&history, profile, start_ms, id, &mut seeded)?;
            }
        }
        Ok(seeded)
    }

    fn start(&self, day: Date, is_today: bool, is_running: bool) -> Result<i64, SeedError> {
        let chance = &*self.chance;
        if is_running {
            return Ok(self.now_ms - (10 + up_to(chance, 60)) * MINUTE_MS);
        }
        if is_today {
            let midnight = self.local_ms(day, Time::midnight())?;
            return Ok(midnight + up_to(chance, (self.now_ms - midnight).max(1)));
        }
        let hour = i8::try_from(9 + up_to(chance, 10)).unwrap_or(9);
        let minute = i8::try_from(up_to(chance, 60)).unwrap_or(0);
        self.local_ms(day, Time::new(hour, minute, 0, 0)?)
    }

    fn session(
        &self,
        history: &UsageHistoryRepository<'_>,
        profile: &Profile,
        start_ms: i64,
        id: String,
        seeded: &mut Seeded,
    ) -> Result<(), SeedError> {
        let chance = &*self.chance;
        let model = profile.model.map(|(model, _)| model);
        let count = 4 + up_to(chance, 20);
        let duration_ms = count * (30_000 + up_to(chance, 90_000));
        let (mut input, mut output) = (0, 0);
        let mut turns = Vec::new();
        for index in 0..count {
            let ts = (start_ms + duration_ms * index / count).min(self.now_ms);
            let input_tokens = 500 + up_to(chance, 6_000);
            let output_tokens = 200 + up_to(chance, 2_500);
            input += input_tokens;
            output += output_tokens;
            let tokens = Number::from(input_tokens).get();
            turns.push(SeededTurn {
                turn_uuid: format!("dev-seed-turn-{id}-{}", seeded.turns),
                ts,
                model,
                usage: TranscriptTurnUsage {
                    input_tokens: input_tokens.into(),
                    output_tokens: output_tokens.into(),
                    cache_creation_input_tokens: floor(tokens * 0.4).into(),
                    cache_read_input_tokens: floor(tokens * (8.0 + chance.next() * 10.0)).into(),
                },
            });
            seeded.turns += 1;
        }
        seeded.ledger.push(SeededTurns {
            session_id: id.clone(),
            turns,
            indexed_at: iso_string((start_ms + duration_ms).min(self.now_ms)),
        });

        let count = Number::from(count).get();
        let in_context =
            |tokens: i64| floor(Number::from(tokens).get() / (count / 3.0).max(1.0)).into();
        let millions = Number::from(input + output).get() / 1_000_000.0;
        let cost = millions * profile.cost_per_million * (0.8 + chance.next() * 0.4);
        let tool_calls = floor(count * (1.0 + chance.next() * 2.0));
        let compactions = if chance.next() < 0.15 { 1 } else { 0 };
        history.record_session_usage(&RecordSessionUsageInput {
            session_record_id: id.clone(),
            session_started_at: iso_string(start_ms),
            session_type: Some("main".to_owned()),
            conversation_id: Some(id.clone()),
            cumulative_cost_usd: Number::new(js::round(cost * 10_000.0) / 10_000.0),
            total_input_tokens: in_context(input),
            total_output_tokens: in_context(output),
            cumulative_duration_ms: Some(duration_ms.into()),
            tool_call_count: tool_calls.into(),
            model_id: model.map(str::to_owned),
            model_display_name: profile.model.map(|(_, name)| name.to_owned()),
            compaction_count: compactions.into(),
            agent: Some(profile.agent.to_owned()),
            effort: pick_effort(profile, chance).map(str::to_owned),
        })?;
        let stats = UsageHistoryGitStatsInput {
            lines_added: up_to(chance, 400).into(),
            lines_removed: up_to(chance, 120).into(),
            files_changed: up_to(chance, 20).into(),
        };
        history.update_git_stats(&id, stats)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Always(f64);

    impl Chance for Always {
        fn next(&self) -> f64 {
            self.0
        }
    }

    #[test]
    fn picks_an_agent_as_the_original_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "seed-usage-profile")
        {
            let chance = Always(case.argument(0));
            let profile = pick_profile(&chance);
            let model = profile.model;
            case.assert_returns(&(
                profile.agent,
                model.map(|(id, _)| id),
                model.map(|(_, name)| name),
                Number::new(profile.cost_per_million),
                pick_effort(profile, &chance),
            ));
        }
    }
}
