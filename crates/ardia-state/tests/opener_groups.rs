mod common;

use ardia_state::actions::Action;
use ardia_state::model::TabPin;
use ardia_state::settings::SettingsPatch;
use common::World;

fn cmd_click_groups(w: &mut World) {
    w.act(Action::UpdateSettings {
        patch: SettingsPatch::new().set("cmdClickCreatesTabGroup", true),
        from_sync: false,
    });
}

#[test]
fn a_background_link_does_not_start_a_group_even_with_legacy_setting() {
    let mut w = World::new();
    let window = w.open();
    let opener = w.open_tab(&window, "https://a.example");
    let plain = w.open_child(&window, &opener, "https://b.example", true);
    assert!(w.state.group_of(plain.as_str()).is_none());
    cmd_click_groups(&mut w);
    let second = w.open_child(&window, &opener, "https://c.example", true);
    assert!(w.state.group_of(second.as_str()).is_none());
    let loner = w.open_tab(&window, "https://e.example");
    let foreground = w.open_child(&window, &loner, "https://d.example", false);
    assert!(
        w.state.group_of(foreground.as_str()).is_none(),
        "a link opened in front never starts a group"
    );
}

#[test]
fn a_link_from_a_grouped_tab_joins_its_group_even_in_front() {
    let mut w = World::new();
    let window = w.open();
    let opener = w.open_tab(&window, "https://a.example");
    let sibling = w.open_tab(&window, "https://b.example");
    let group = w
        .act(Action::CreateGroup {
            tabs: vec![opener.clone(), sibling],
            name: "Work".into(),
        })
        .group
        .expect("group");
    let child = w.open_child(&window, &opener, "https://c.example", false);
    assert_eq!(
        w.state.group_of(child.as_str()).map(|g| g.id.clone()),
        Some(group)
    );
}

#[test]
fn a_pinned_opener_does_not_create_a_new_group() {
    let mut w = World::new();
    let window = w.open();
    let pinned = w.open_tab(&window, "https://mail.example");
    w.act(Action::SetPin {
        tab: pinned.clone(),
        pin: Some(TabPin::Row),
    });
    let ignored = w.open_child(&window, &pinned, "https://a.example", true);
    assert!(w.state.group_of(ignored.as_str()).is_none());
    cmd_click_groups(&mut w);
    let first = w.open_child(&window, &pinned, "https://b.example", true);
    assert!(w.state.group_of(first.as_str()).is_none());
}
