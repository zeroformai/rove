pub const SCRIPT: &str = include_str!("back-swipe.js");

// The DOM Navigation API hides cross-origin history entries. Use the WebView's
// actual back availability without passing any history URLs to the document.
pub fn configure(can_go_back: bool, reduce_motion: bool) -> &'static str {
    if can_go_back && !reduce_motion {
        "window.dispatchEvent(new CustomEvent('__rove_back_swipe', {detail:true}))"
    } else {
        "window.dispatchEvent(new CustomEvent('__rove_back_swipe', {detail:false}))"
    }
}
