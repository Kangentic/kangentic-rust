//! The time and the ids that new rows get.

use jiff::Timestamp;
use uuid::Uuid;

/// Where a new row's time and id come from. A test passes fixed ones.
pub trait Stamps {
    /// The time now, as `new Date().toISOString()` writes it: `2026-12-23T09:08:07.654Z`.
    fn now(&self) -> String;

    /// A new random id, in the form of a version 4 UUID.
    fn new_id(&self) -> String;
}

/// The computer's clock, and random ids.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemStamps;

impl Stamps for SystemStamps {
    fn now(&self) -> String {
        Timestamp::now()
            .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string()
    }

    fn new_id(&self) -> String {
        Uuid::new_v4().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_has_the_form_javascript_gives_it() {
        let now = SystemStamps.now();
        assert_eq!(now.len(), "2026-12-23T09:08:07.654Z".len(), "{now}");
        assert_eq!(&now[19..20], ".");
        assert!(now.ends_with('Z'));
        assert!(now.parse::<Timestamp>().is_ok());
    }

    #[test]
    fn an_id_is_a_version_4_uuid() {
        let id = SystemStamps.new_id();
        assert_eq!(Uuid::parse_str(&id).unwrap().get_version_num(), 4);
        assert_eq!(id, id.to_lowercase());
        assert_ne!(id, SystemStamps.new_id());
    }
}
