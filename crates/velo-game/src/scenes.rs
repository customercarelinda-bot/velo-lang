//! A scene switch commits at full black. Commands arriving mid-transition
//! remain ordered, including multiple commands in a single update.
use std::collections::VecDeque;

#[derive(Debug)]
pub enum Change {
    Push(String),
    Pop,
    Switch(String),
}
#[derive(Debug)]
struct Transition {
    change: Option<Change>,
    duration: f64,
    elapsed: f64,
}
#[derive(Debug, Default)]
pub struct Scenes {
    stack: Vec<String>,
    queue: VecDeque<Transition>,
}
impl Scenes {
    pub fn current(&self) -> &str {
        self.stack.last().map_or("", String::as_str)
    }
    pub fn depth(&self) -> usize {
        self.stack.len()
    }
    pub fn opacity(&self) -> f32 {
        self.queue.front().map_or(0., |t| {
            (1. - (2. * t.elapsed / t.duration - 1.).abs()) as f32
        })
    }
    pub fn transitioning(&self) -> bool {
        !self.queue.is_empty()
    }
    pub fn change(&mut self, change: Change, duration: f64) -> Result<(), String> {
        if !duration.is_finite() || duration < 0. {
            return Err("scene transition duration must be finite and non-negative".into());
        }
        self.queue.push_back(Transition {
            change: Some(change),
            duration,
            elapsed: 0.,
        });
        self.advance(0.);
        Ok(())
    }
    pub fn advance(&mut self, mut delta: f64) {
        while let Some(t) = self.queue.front_mut() {
            let used = delta.min(t.duration - t.elapsed);
            delta -= used;
            t.elapsed += used;
            if t.elapsed >= t.duration * 0.5 {
                match t.change.take() {
                    Some(Change::Push(s)) => self.stack.push(s),
                    Some(Change::Switch(s)) => {
                        self.stack.pop();
                        self.stack.push(s);
                    }
                    Some(Change::Pop) => {
                        self.stack.pop();
                    }
                    None => {}
                }
            }
            if t.elapsed < t.duration {
                break;
            }
            self.queue.pop_front();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{Change::*, Scenes};
    #[test]
    fn swaps_once_at_black_and_unwinds_overlay() {
        let mut scenes = Scenes::default();
        scenes.change(Push("menu".into()), 0.).unwrap();
        scenes.change(Switch("level".into()), 1.).unwrap();
        scenes.advance(0.25);
        assert_eq!((scenes.current(), scenes.opacity()), ("menu", 0.5));
        scenes.advance(0.25);
        assert_eq!((scenes.current(), scenes.opacity()), ("level", 1.));
        scenes.change(Push("paused".into()), 0.).unwrap();
        scenes.advance(0.5);
        assert_eq!((scenes.current(), scenes.depth()), ("paused", 2));
        scenes.change(Pop, 0.).unwrap();
        assert_eq!(
            (scenes.current(), scenes.depth(), scenes.opacity()),
            ("level", 1, 0.)
        );
        assert!(!scenes.transitioning());
    }
    #[test]
    fn crossing_multiple_boundaries_retains_remainder() {
        let mut s = Scenes::default();
        s.change(Pop, 0.).unwrap();
        assert_eq!(s.current(), "");
        assert!(s.change(Pop, f64::INFINITY).is_err());
        s.change(Push("a".into()), 0.5).unwrap();
        s.change(Push("b".into()), 1.).unwrap();
        s.advance(1.25);
        assert_eq!((s.current(), s.opacity()), ("b", 0.5));
    }
}
