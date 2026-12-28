//! [`Locale`] in settings and messages: its code, such as `"zh-CN"`.
//!
//! Not a derive in `locale.rs`, because the build script includes that file and has no use for serde.

use serde::de::{Error, Unexpected};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Locale;

impl Serialize for Locale {
    fn serialize<Output: Serializer>(
        &self,
        serializer: Output,
    ) -> Result<Output::Ok, Output::Error> {
        serializer.serialize_str(self.code())
    }
}

impl<'de> Deserialize<'de> for Locale {
    fn deserialize<Input: Deserializer<'de>>(deserializer: Input) -> Result<Self, Input::Error> {
        let code = String::deserialize(deserializer)?;
        Self::from_code(&code).ok_or_else(|| {
            Input::Error::invalid_value(Unexpected::Str(&code), &"a language of the app")
        })
    }
}
