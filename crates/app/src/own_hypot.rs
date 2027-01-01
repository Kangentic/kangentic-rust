//! The C function `hypot`, which the program brings itself on Linux.
//!
//! glibc 2.35 has a new version of it, and a program that was built there asks for that one. Nothing else in the packages needs more than
//! 2.34, which is what RHEL 9 and its rebuilds have. Without this file the app does not start there.

/// The length of the longest side of a right triangle, for every part of the program that asks the C library for it.
// SAFETY: it has the arguments and the answer of the C function, never panics and has no state. A library that the program loads, such as
// one of GTK, may find this one too.
#[unsafe(no_mangle)]
extern "C" fn hypot(x: f64, y: f64) -> f64 {
    // Never `f64::hypot`, which would call this function.
    libm::hypot(x, y)
}

#[cfg(test)]
mod tests {
    use std::hint::black_box;
    use std::process::Command;

    // runs-here: it starts `readelf` alone, which reads the program of this test.
    #[test]
    fn the_program_has_the_function_and_asks_no_system_for_it() {
        let hypot = |x: f64, y: f64| black_box(x).hypot(black_box(y));
        assert!((hypot(3.0, -4.0) - 5.0).abs() < f64::EPSILON);
        assert!(hypot(f64::NAN, f64::NEG_INFINITY).is_infinite());
        assert!(hypot(f64::NAN, 1.0).is_nan());
        // Their squares are larger than any number.
        assert!((hypot(3e200, 4e200) / 5e200 - 1.0).abs() < 1e-15);
        // And smaller than any.
        assert!((hypot(3e-200, 4e-200) / 5e-200 - 1.0).abs() < 1e-15);

        let program = std::env::current_exe().unwrap();
        let list = Command::new("readelf")
            .env("LC_ALL", "C")
            .args(["--wide", "--dyn-syms"])
            .arg(program)
            .output()
            .unwrap();
        let said = String::from_utf8(list.stdout).unwrap();
        assert!(said.contains(" UND "), "{said}");
        let of_system = said
            .lines()
            .find(|line| line.contains(" UND ") && line.contains(" hypot"));
        assert_eq!(of_system, None);
    }
}
