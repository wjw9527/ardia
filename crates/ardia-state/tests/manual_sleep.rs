mod common;

use ardia_state::Action;
use ardia_state::model::Orientation;
use common::{World, check_invariants};

#[test]
fn manual_sleep_switches_away_from_the_split_and_keeps_its_layout() {
    let mut w = World::new();
    let window = w.open();
    let fallback = w.open_tab(&window, "https://example.com/fallback");
    let left = w.open_tab(&window, "https://example.com/left");
    let right = w.open_tab(&window, "https://example.com/right");
    w.act(Action::SplitTabs {
        tabs: vec![left.clone(), right.clone()],
        orientation: Orientation::Horizontal,
    });

    w.act(Action::SleepTabs {
        tabs: vec![right.clone()],
    });
    assert!(!w.state.tabs[&right].page.is_asleep());

    w.act(Action::SleepTabsFromMenu {
        tabs: vec![left.clone(), right.clone()],
    });
    assert_eq!(w.active(&window), fallback);
    assert!(w.state.tabs[&left].page.is_asleep());
    assert!(w.state.tabs[&right].page.is_asleep());
    let split = w.state.split_of(left.as_str()).expect("preserved split");
    assert!(split.tab_ids().contains(&right));

    w.act(Action::ActivateTab { tab: right.clone() });
    assert!(!w.state.tabs[&right].page.is_asleep());
    check_invariants(&w.state);
}

#[test]
fn manual_sleep_opens_a_blank_tab_when_no_other_awake_tab_is_available() {
    let mut w = World::new();
    let window = w.open();
    let tab = w.open_tab(&window, "https://example.com/");
    let others: Vec<_> = w.state.windows[&window]
        .tab_ids
        .iter()
        .filter(|id| *id != &tab)
        .cloned()
        .collect();
    if !others.is_empty() {
        w.act(Action::CloseTabs {
            tabs: others,
            last_closes_window: false,
        });
    }
    w.act(Action::SleepTabsFromMenu {
        tabs: vec![tab.clone()],
    });
    let active = w.active(&window);
    assert_ne!(tab, active);
    assert!(w.state.tabs[&active].url.is_empty());
    assert!(w.state.tabs[&tab].page.is_asleep());
    check_invariants(&w.state);
}
