use rune::El;
use rune_kit::ScrollBar;

use crate::theme::{self, size};

#[track_caller]
pub(in crate::view) fn overlay_scrolled(viewport: El) -> El {
    viewport.scroll_bar_styled(theme::panel_scroll_bar_style())
}

// Rune lets a negative margin widen only a box without a width of its own: no `w_full` here.
#[track_caller]
pub(in crate::view) fn scrolled_into_margin(viewport: El) -> El {
    overlay_scrolled(
        viewport
            .pr(size::SCROLLBAR_GUTTER)
            .mr(-size::SCROLLBAR_GUTTER),
    )
}
