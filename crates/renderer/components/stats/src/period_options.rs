//! The ranges the dashboard offers.

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::UsageTimePeriod;

#[derive(Debug, Clone, Copy)]
pub struct PeriodOption {
    pub value: UsageTimePeriod,
    pub label: Message,
}

const fn option(value: UsageTimePeriod, label: Message) -> PeriodOption {
    PeriodOption { value, label }
}

pub const PERIOD_OPTIONS: [PeriodOption; 5] = [
    option(
        UsageTimePeriod::Live,
        msg!("Live", context: "Usage statistics"),
    ),
    option(UsageTimePeriod::Today, msg!("Today")),
    option(UsageTimePeriod::Week, msg!("This Week")),
    option(UsageTimePeriod::Month, msg!("This Month")),
    option(UsageTimePeriod::All, msg!("All Time")),
];
