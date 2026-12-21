//! The order is the public Int encoding shared with std.game.fx. The tests
//! compare every entry with the bundled Velo module.
use std::f64::consts::{FRAC_PI_2, PI, TAU};

macro_rules! curves {
    ($($variant:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Ease { $($variant),+ }
        impl Ease {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
        }
    };
}
curves! {
    Linear,
    EaseInQuad,
    EaseOutQuad,
    EaseInOutQuad,
    EaseInCubic,
    EaseOutCubic,
    EaseInOutCubic,
    EaseInQuart,
    EaseOutQuart,
    EaseInOutQuart,
    EaseInQuint,
    EaseOutQuint,
    EaseInOutQuint,
    EaseInSine,
    EaseOutSine,
    EaseInOutSine,
    EaseInExpo,
    EaseOutExpo,
    EaseInOutExpo,
    EaseInCirc,
    EaseOutCirc,
    EaseInOutCirc,
    EaseInBack,
    EaseOutBack,
    EaseInOutBack,
    EaseInBounce,
    EaseOutBounce,
    EaseInOutBounce,
    EaseInElastic,
    EaseOutElastic,
    EaseInOutElastic,
}

impl Ease {
    pub fn from_code(code: i64) -> Result<Self, String> {
        usize::try_from(code)
            .ok()
            .and_then(|index| Self::ALL.get(index).copied())
            .ok_or_else(|| format!("unknown Tween easing curve {code}"))
    }

    /// Input outside 0..1 holds the corresponding endpoint. Allow elastic and
    /// back curves to overshoot in between, even for a descending interval.
    pub fn value(self, start: f64, end: f64, progress: f64) -> f64 {
        if progress <= 0. {
            return start;
        }
        if progress >= 1. {
            return end;
        }
        let f = self.sample(progress);
        start * (1. - f) + end * f
    }

    pub fn sample(self, t: f64) -> f64 {
        use Ease::*;
        if t <= 0. {
            return 0.;
        }
        if t >= 1. {
            return 1.;
        }
        match self {
            Linear => t,
            EaseInQuad => t * t,
            EaseOutQuad => t * (2. - t),
            EaseInOutQuad => in_out(t, |x| x * x),
            EaseInCubic => t.powi(3),
            EaseOutCubic => 1. - (1. - t).powi(3),
            EaseInOutCubic => in_out(t, |x| x.powi(3)),
            EaseInQuart => t.powi(4),
            EaseOutQuart => 1. - (1. - t).powi(4),
            EaseInOutQuart => in_out(t, |x| x.powi(4)),
            EaseInQuint => t.powi(5),
            EaseOutQuint => 1. - (1. - t).powi(5),
            EaseInOutQuint => in_out(t, |x| x.powi(5)),
            EaseInSine => 1. - (t * FRAC_PI_2).cos(),
            EaseOutSine => (t * FRAC_PI_2).sin(),
            EaseInOutSine => (1. - (t * PI).cos()) * 0.5,
            EaseInExpo => (10. * (t - 1.)).exp2(),
            EaseOutExpo => 1. - (-10. * t).exp2(),
            EaseInOutExpo => in_out(t, |x| (10. * (x - 1.)).exp2()),
            EaseInCirc => 1. - (1. - t * t).sqrt(),
            EaseOutCirc => (t * (2. - t)).sqrt(),
            EaseInOutCirc => in_out(t, |x| 1. - (1. - x * x).sqrt()),
            EaseInBack => back(t, 1.70158),
            EaseOutBack => 1. - back(1. - t, 1.70158),
            EaseInOutBack => in_out(t, |x| back(x, 1.70158 * 1.525)),
            EaseInBounce => 1. - bounce(1. - t),
            EaseOutBounce => bounce(t),
            EaseInOutBounce => in_out(t, |x| 1. - bounce(1. - x)),
            EaseInElastic => elastic(t, 0.3),
            EaseOutElastic => 1. - elastic(1. - t, 0.3),
            EaseInOutElastic => in_out(t, |x| elastic(x, 0.45)),
        }
    }
}

fn in_out(t: f64, inward: impl Fn(f64) -> f64) -> f64 {
    if t < 0.5 {
        0.5 * inward(2. * t)
    } else {
        1. - 0.5 * inward(2. - 2. * t)
    }
}
fn back(t: f64, k: f64) -> f64 {
    t * t * ((k + 1.) * t - k)
}
fn elastic(t: f64, period: f64) -> f64 {
    ((t - 1.) * 10.).exp2() * ((t - 1.) * TAU / period).cos()
}
fn bounce(t: f64) -> f64 {
    let x = t * 2.75;
    if x < 1. {
        x * x
    } else if x < 2. {
        (x - 1.5).powi(2) + 0.75
    } else if x < 2.5 {
        (x - 2.25).powi(2) + 0.9375
    } else {
        (x - 2.625).powi(2) + 0.984375
    }
}
