//! The places where JavaScript's arithmetic answers differently from Rust's.

pub(crate) use kangentic_shared_domain::js::round;

/// `Math.min(left, right)`, which is NaN when either is.
pub(crate) fn min(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.min(right)
    }
}

/// `Math.max(left, right)`, which is NaN when either is.
pub(crate) fn max(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else {
        left.max(right)
    }
}

/// `Math.hypot(x, y)`, rounded the way V8 does it.
pub(crate) fn hypot(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    let largest = max(x, y);
    if largest == 0.0 {
        return 0.0;
    }
    let (x, y) = (x / largest, y / largest);
    (x * x + y * y).sqrt() * largest
}

/// `value ** 3`. V8 rounds it once, where `value * value * value` rounds twice and `libm::pow` can be one
/// step off.
pub(crate) fn cube(value: f64) -> f64 {
    let square = value * value;
    let square_error = libm::fma(value, value, -square);
    let cube = square * value;
    let cube_error = libm::fma(square, value, -cube);
    cube + (cube_error + square_error * value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_not_a_number() {
        assert!(min(f64::NAN, 1.0).is_nan() && max(1.0, f64::NAN).is_nan());
        assert!(hypot(f64::NAN, 1.0).is_nan());
        assert_eq!(hypot(f64::NAN, f64::INFINITY), f64::INFINITY);
    }
}
