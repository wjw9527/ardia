mod common;

use ardia_state::Action;
use ardia_state::settings::SettingsPatch;
use common::World;

#[test]
fn an_auto_hidden_sidebar_has_a_flush_square_page_on_full_screen_restore() {
    let mut w = World::new();
    let window = w.open();
    w.act(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("tabLayout", "sidebar")
            .set("autoHideTabs", true)
            .set("pageFrame", 9)
            .set("pageFrameZeroWhenTabsHidden", false)
            .set("pageFrameZeroInFullScreen", false),
        from_sync: false,
    });
    assert_eq!(w.state.page_frame_inset_in(window.as_str(), false), 9.0);
    assert_eq!(w.state.page_frame_inset_in(window.as_str(), true), 0.0);
    w.act(Action::SetFullScreen {
        window: window.clone(),
        on: true,
        display: None,
    });
    let page = w.state.page_frame(window.as_str(), 16.0);
    assert_eq!((page.inset, page.radius), (0.0, 0.0));
    // Preserve the upstream menu-bar-specific setting and do not change docked windows.
    assert_eq!(
        w.state.page_frame_inset_under_menu_bar(window.as_str(), true, true),
        0.0
    );
    w.act(Action::ToggleSidebar {
        window: window.clone(),
    });
    assert_eq!(w.state.page_frame_inset_in(window.as_str(), true), 9.0);
}
