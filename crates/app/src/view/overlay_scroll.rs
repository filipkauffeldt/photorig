use rune::El;
use rune_kit::ScrollBar;

use crate::theme;

#[track_caller]
pub(in crate::view) fn overlay_scrolled(viewport: El) -> El {
    viewport.scroll_bar_styled(theme::panel_scroll_bar_style())
}
