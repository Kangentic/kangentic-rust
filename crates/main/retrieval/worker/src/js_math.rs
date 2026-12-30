//! `Math.log` as V8 has it. The logarithms of `std` and of `libm` differ from it in the last bit, and that bit
//! decides the order of two region names whose scores are equal on paper.
//!
//! The formula and its numbers are those of fdlibm's `e_log.c`:
//!
//! > Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//! >
//! > Developed at `SunSoft`, a Sun Microsystems, Inc. business. Permission to use, copy, modify, and distribute
//! > this software is freely granted, provided that this notice is preserved.

const LN2_HIGH: f64 = 6.931_471_803_691_238e-1;
const LN2_LOW: f64 = 1.908_214_929_270_587_7e-10;
const FACTORS: [f64; 7] = [
    6.666_666_666_666_735e-1,
    3.999_999_999_940_942e-1,
    2.857_142_874_366_239e-1,
    2.222_219_843_214_978_4e-1,
    1.818_357_216_161_805e-1,
    1.531_383_769_920_937_3e-1,
    1.479_819_860_511_658_6e-1,
];
const MANTISSA_HIGH: u32 = 0x000f_ffff;

/// The natural logarithm of a normal number above 0.
pub fn log(value: f64) -> f64 {
    let bits = value.to_bits();
    let high = u32::try_from(bits >> 32).unwrap_or_default();
    let mantissa = high & MANTISSA_HIGH;
    // Halves the number when it is above the square root of 2.
    let halved = (mantissa + 0x0009_5f64) & 0x0010_0000;
    let exponent = f64::from(high >> 20) - 1023.0 + f64::from(halved >> 20);
    let reduced = f64::from_bits(
        u64::from(mantissa | (halved ^ 0x3ff0_0000)) << 32 | (bits & u64::from(u32::MAX)),
    );
    let part = reduced - 1.0;
    let whole_high = exponent * LN2_HIGH;
    let whole_low = exponent * LN2_LOW;
    let whole = exponent != 0.0;

    if MANTISSA_HIGH & (2 + mantissa) < 3 {
        if part == 0.0 {
            return whole_high + whole_low;
        }
        let rest = part * part * (0.5 - 0.333_333_333_333_333_3 * part);
        return if whole {
            whole_high - ((rest - whole_low) - part)
        } else {
            part - rest
        };
    }
    let ratio = part / (2.0 + part);
    let square = ratio * ratio;
    let fourth = square * square;
    let odd = fourth * (FACTORS[1] + fourth * (FACTORS[3] + fourth * FACTORS[5]));
    let even =
        square * (FACTORS[0] + fourth * (FACTORS[2] + fourth * (FACTORS[4] + fourth * FACTORS[6])));
    let rest = even + odd;
    if (0x0006_147a..=0x0006_b851).contains(&mantissa) {
        let half = 0.5 * part * part;
        if whole {
            whole_high - ((half - (ratio * (half + rest) + whole_low)) - part)
        } else {
            part - (half - ratio * (half + rest))
        }
    } else if whole {
        whole_high - ((ratio * (part - rest) - whole_low) - part)
    } else {
        part - ratio * (part - rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Math.log` of 1, 2 and 4, which lie on the short path that the recording does not take.
    #[test]
    fn has_the_exact_answers_at_the_powers_of_two() {
        use std::f64::consts::LN_2;
        for (value, answer) in [(1.0_f64, 0.0_f64), (2.0, LN_2), (4.0, 2.0 * LN_2)] {
            assert_eq!(log(value).to_bits(), answer.to_bits(), "{value}");
        }
    }

    #[test]
    fn has_every_bit_of_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "log") {
            let values: Vec<f64> = case.argument(0);
            case.assert_returns(&values.into_iter().map(log).collect::<Vec<_>>());
        }
    }
}
