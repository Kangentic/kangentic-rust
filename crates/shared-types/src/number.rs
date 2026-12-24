//! JavaScript's one number type.

use std::cmp::Ordering;
use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use serde::de::{Deserialize, Deserializer, Error, Visitor};
use serde::ser::{Serialize, Serializer};

/// Past this, not every whole number has an `f64` of its own.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// A TypeScript `number`.
///
/// It is an `f64`, as in JavaScript, and writes itself to JSON the way `JSON.stringify` does: a whole
/// number has no `.0`, `-0` is `0`, and `NaN` and the infinities are `null`. Two ranges get another text for
/// the same value: from 1e-6 up to 1e-5 (`1e-6`, not `0.000001`), and whole numbers past 2^53 - 1 and below
/// 1e21 (`1e+16`, not `10000000000000000`).
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
pub struct Number(f64);

impl Number {
    /// Zero.
    pub const ZERO: Self = Self(0.0);

    /// A number from its `f64`.
    #[must_use]
    pub const fn new(value: f64) -> Self {
        Self(value)
    }

    /// The number as an `f64`.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }

    /// The number as an `i64`, when it is whole and below 2^53 either way.
    #[must_use]
    pub fn as_i64(self) -> Option<i64> {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole and below 2^53, so it is exact"
        )]
        (self.0.fract() == 0.0 && self.0.abs() <= MAX_SAFE_INTEGER).then_some(self.0 as i64)
    }
}

macro_rules! from_exact {
    ($($kind:ty),+) => {
        $(impl From<$kind> for Number {
            fn from(value: $kind) -> Self {
                Self(f64::from(value))
            }
        })+
    };
}
from_exact!(f64, f32, i32, i16, i8, u32, u16, u8);

macro_rules! from_rounded {
    ($($kind:ty),+) => {
        $(impl From<$kind> for Number {
            /// Rounds past 2^53, as JavaScript does.
            #[expect(clippy::cast_precision_loss, reason = "JavaScript rounds here too")]
            fn from(value: $kind) -> Self {
                Self(value as f64)
            }
        })+
    };
}
from_rounded!(i64, u64, usize);

impl PartialEq<f64> for Number {
    fn eq(&self, other: &f64) -> bool {
        self.0 == *other
    }
}

impl PartialOrd<f64> for Number {
    fn partial_cmp(&self, other: &f64) -> Option<Ordering> {
        self.0.partial_cmp(other)
    }
}

macro_rules! arithmetic {
    ($($operation:ident $method:ident),+) => {
        $(impl $operation for Number {
            type Output = Self;

            fn $method(self, other: Self) -> Self {
                Self($operation::$method(self.0, other.0))
            }
        })+
    };
}
arithmetic!(Add add, Sub sub, Mul mul, Div div);

impl Neg for Number {
    type Output = Self;

    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl AddAssign for Number {
    fn add_assign(&mut self, other: Self) {
        self.0 += other.0;
    }
}

impl SubAssign for Number {
    fn sub_assign(&mut self, other: Self) {
        self.0 -= other.0;
    }
}

impl Sum for Number {
    fn sum<I: Iterator<Item = Self>>(numbers: I) -> Self {
        numbers.fold(Self::ZERO, Add::add)
    }
}

/// The text `String(value)` gives.
impl fmt::Display for Number {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.0;
        let size = value.abs();
        if value.is_nan() {
            formatter.pad("NaN")
        } else if value.is_infinite() {
            formatter.pad(if value > 0.0 { "Infinity" } else { "-Infinity" })
        } else if value == 0.0 {
            formatter.pad("0")
        } else if size >= 1e21 {
            formatter.pad(&format!("{value:e}").replace('e', "e+"))
        } else if size < 1e-6 {
            formatter.pad(&format!("{value:e}"))
        } else {
            formatter.pad(&value.to_string())
        }
    }
}

impl Serialize for Number {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(whole) = self.as_i64() {
            serializer.serialize_i64(whole)
        } else if self.0.is_finite() {
            serializer.serialize_f64(self.0)
        } else {
            serializer.serialize_unit()
        }
    }
}

struct NumberVisitor;

impl Visitor<'_> for NumberVisitor {
    type Value = Number;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a number")
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Number, E> {
        Ok(Number(value))
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<Number, E> {
        Ok(value.into())
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<Number, E> {
        Ok(value.into())
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_f64(NumberVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use proptest::prelude::*;

    #[test]
    fn has_the_text_javascript_gives_it() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "number-text") {
            let number: Number = case.argument(0);
            case.assert_returns(&number.to_string());
        }
    }

    #[test]
    fn is_written_as_json_stringify_writes_it() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "number-json") {
            let number: Number = case.argument(0);
            case.assert_returns(&serde_json::to_string(&number).unwrap());
        }
    }

    #[test]
    fn writes_the_values_json_cannot_hold_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "number-special") {
            let number = Number::new(case.argument::<String>(0).parse().unwrap());
            case.assert_returns(&(number.to_string(), serde_json::to_string(&number).unwrap()));
        }
    }

    #[test]
    fn calculates_as_javascript_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "number-arithmetic") {
            let (left, right): (Number, Number) = (case.argument(0), case.argument(1));
            let (mut added, mut taken) = (left, left);
            added += right;
            taken -= right;
            assert_eq!([left, right].into_iter().sum::<Number>(), added);
            case.assert_returns(
                &[added, taken, left * right, left / right, -left].map(|number| number.to_string()),
            );
            assert_eq!((left + right, left - right), (added, taken));
        }
    }

    proptest! {
        #[test]
        fn reads_back_what_it_wrote(value in proptest::num::f64::NORMAL | proptest::num::f64::ZERO) {
            let written = serde_json::to_string(&Number::new(value)).unwrap();
            prop_assert_eq!(serde_json::from_str::<Number>(&written).unwrap(), value);
        }
    }
}
