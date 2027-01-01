use std::time::{Duration, Instant};

// A hidden WebView2 renderer may stop scheduling animation frames.
const FIRST_SHOW_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) struct FirstShow {
    pub(super) deadline: Instant,
    pub(super) presented: bool,
}

impl FirstShow {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            deadline: now + FIRST_SHOW_TIMEOUT,
            presented: false,
        }
    }

    pub(super) fn should_show(&self, now: Instant, ready: bool, layout_ready: bool) -> bool {
        now >= self.deadline || (self.presented && ready && layout_ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_as_soon_as_paint_and_layout_are_ready_in_either_order() {
        let now = Instant::now();
        let mut startup = FirstShow::new(now);
        assert!(!startup.should_show(now, true, true));
        startup.presented = true;
        assert!(startup.should_show(now, true, true));

        let mut early_paint = FirstShow::new(now);
        early_paint.presented = true;
        assert!(!early_paint.should_show(now, false, true));
        assert!(!early_paint.should_show(now, true, false));
        assert!(early_paint.should_show(now, true, true));
    }

    #[test]
    fn timeout_does_not_depend_on_renderer_messages() {
        let now = Instant::now();
        let mut startup = FirstShow::new(now);
        let deadline = now + Duration::from_secs(3);
        assert!(!startup.should_show(deadline - Duration::from_millis(1), true, true));
        assert!(startup.should_show(deadline, true, true));
        assert!(startup.should_show(deadline, false, false));
        startup.presented = true;
        assert!(startup.should_show(deadline, true, false));
    }
}
