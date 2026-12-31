//! A value from outside the page, before anything has checked it: a command's argument, or what a board's
//! page posted.

/// A JavaScript value, as far as the viewer reads one.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Loose {
    /// `undefined`, and a key that is not there.
    #[default]
    Missing,
    Null,
    Bool(bool),
    /// Any number, `NaN` and the infinities included.
    Number(f64),
    Text(String),
    List(Vec<Loose>),
    Record(Vec<(String, Loose)>),
}

impl Loose {
    /// For a value that is there and that nothing here can read.
    pub const UNREADABLE: Self = Self::List(Vec::new());

    /// The value under a key. A value that is no record has none.
    #[must_use]
    pub fn get(&self, key: &str) -> &Self {
        const MISSING: &Loose = &Loose::Missing;
        match self {
            Self::Record(entries) => {
                let found = entries.iter().find(|(name, _)| name == key);
                found.map_or(MISSING, |(_, value)| value)
            }
            _ => MISSING,
        }
    }

    #[must_use]
    pub fn is_record(&self) -> bool {
        matches!(self, Self::Record(_))
    }

    #[must_use]
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }

    #[must_use]
    pub fn is_true(&self) -> bool {
        matches!(self, Self::Bool(true))
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    /// A number that is neither `NaN` nor infinite.
    #[must_use]
    pub fn as_finite(&self) -> Option<f64> {
        self.as_number().filter(|number| number.is_finite())
    }

    /// `Number.isInteger(value)`.
    #[must_use]
    pub fn as_integer(&self) -> Option<f64> {
        self.as_finite().filter(|number| number.fract() == 0.0)
    }

    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }
}

impl From<&str> for Loose {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

/// `value`, or a value that is missing.
impl<T: Into<Self>> From<Option<T>> for Loose {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Missing, Into::into)
    }
}

impl From<String> for Loose {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

/// The number these digits write, rounded once however many there are.
#[expect(clippy::cast_precision_loss, reason = "this is where it is rounded")]
fn rounded_once(digits: &[u32], radix: u32) -> f64 {
    let (mut leading, mut scale) = (0_u128, 1.0);
    for digit in digits {
        if leading >> 120 == 0 {
            leading = leading * u128::from(radix) + u128::from(*digit);
        } else {
            // Too far down to change anything but which way a tie goes.
            leading |= u128::from(*digit != 0);
            scale *= f64::from(radix);
        }
    }
    leading as f64 * scale
}

/// `Number(text)`.
#[must_use]
pub(crate) fn number_of(text: &str) -> f64 {
    let text = kangentic_shared_domain::js::trim(text);
    let whole = |radix| {
        let digits = text.get(2..).unwrap_or_default();
        let digits: Option<Vec<u32>> = digits.chars().map(|digit| digit.to_digit(radix)).collect();
        digits
            .filter(|digits| !digits.is_empty())
            .map_or(f64::NAN, |digits| rounded_once(&digits, radix))
    };
    match text.get(..2) {
        Some("0x" | "0X") => return whole(16),
        Some("0o" | "0O") => return whole(8),
        Some("0b" | "0B") => return whole(2),
        _ => {}
    }
    match text.trim_start_matches(['+', '-']) {
        "" if text.is_empty() => 0.0,
        "Infinity" => text.parse().unwrap_or(f64::NAN),
        // Rust also reads `inf` and `nan`.
        rest if rest.starts_with(|first: char| first.is_ascii_digit() || first == '.') => {
            text.parse().unwrap_or(f64::NAN)
        }
        _ => f64::NAN,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::Value;

    /// A recorded value. The recorder writes what JSON cannot hold as `{ "$js": kind, "value": text }`.
    pub(crate) fn loose(value: &Value) -> Loose {
        match value {
            Value::Null => Loose::Null,
            Value::Bool(value) => Loose::Bool(*value),
            Value::Number(value) => Loose::Number(value.as_f64().unwrap()),
            Value::String(value) => Loose::Text(value.clone()),
            Value::Array(items) => Loose::List(items.iter().map(loose).collect()),
            Value::Object(entries) => match entries.get("$js").and_then(Value::as_str) {
                Some("undefined") => Loose::Missing,
                Some("number") => {
                    Loose::Number(entries["value"].as_str().unwrap().parse().unwrap())
                }
                Some(other) => panic!("no such value here: {other}"),
                None => Loose::Record(
                    entries
                        .iter()
                        .map(|(key, value)| (key.clone(), loose(value)))
                        .collect(),
                ),
            },
        }
    }

    #[test]
    fn reads_a_number_as_javascript_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "number-of") {
            let number = number_of(&case.argument::<String>(0));
            // JSON holds no NaN or infinity, so the recording is the number's text.
            case.assert_returns(&kangentic_shared_types::Number::new(number).to_string());
        }
    }
}
