pub const SCRIPT: &str = concat!(include_str!("back-swipe.js"), "\n", include_str!("smooth-scroll.js"));

// The Navigation API hides cross-origin history. Only pass availability,
// never the history URLs, to the document.
pub fn configure(can_go_back: bool, reduce_motion: bool) -> String {
    format!(
        "window.dispatchEvent(new CustomEvent('__rove_page_motion', \
         {{detail:{{back:{can_go_back},reduce:{reduce_motion}}}}}))"
    )
}
