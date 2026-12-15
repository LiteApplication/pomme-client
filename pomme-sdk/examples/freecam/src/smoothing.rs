const MAX_STEP_SECONDS: f64 = 0.25;

/// The share of the way to the target a frame covers: `smoothing` is the time
/// constant in seconds, so the same time covers the same share at any frame
/// rate. No smoothing covers it all at once.
pub fn blend(smoothing: f64, seconds: f64) -> f64 {
    if smoothing <= 0.0 {
        return 1.0;
    }
    1.0 - (-seconds.clamp(0.0, MAX_STEP_SECONDS) / smoothing).exp()
}

pub fn ease(current: f64, target: f64, blend: f64) -> f64 {
    current + (target - current) * blend
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_smoothing_reaches_the_target_at_once() {
        assert_eq!(blend(0.0, 0.016), 1.0);
        assert_eq!(ease(2.0, 10.0, blend(0.0, 0.016)), 10.0);
    }

    #[test]
    fn two_half_frames_ease_as_far_as_one_frame() {
        let smoothing = 0.2;
        let half = blend(smoothing, 0.01);
        let twice = ease(ease(0.0, 8.0, half), 8.0, half);
        let once = ease(0.0, 8.0, blend(smoothing, 0.02));
        assert!((twice - once).abs() < 1e-12);
    }

    #[test]
    fn easing_approaches_without_overshooting() {
        let mut value = 0.0;
        for _ in 0..200 {
            let next = ease(value, 1.0, blend(0.15, 0.016));
            assert!(next >= value && next <= 1.0);
            value = next;
        }
        assert!(value > 0.99);
    }

    #[test]
    fn a_long_stall_does_not_jump_further_than_the_cap_allows() {
        assert_eq!(blend(0.1, 60.0), blend(0.1, MAX_STEP_SECONDS));
        assert_eq!(blend(0.1, -1.0), 0.0);
    }
}
