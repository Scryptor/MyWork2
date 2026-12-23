use pcd::{
    ExtraKey, ExtraKeyResult as Result, Layout,
    checks::{
        key_catalog::*,
        keyboard::{
            KeyEvent::{self, *},
            KeyMap, KeyState, Mark,
        },
    },
    report::fields::layout_ids,
};
use std::collections::BTreeSet;

#[test]
fn key_catalog_covers_positions() {
    let ids: BTreeSet<_> = catalog().iter().map(|p| p.id).collect();
    assert_eq!(ids.len(), 151);
    assert_eq!(ids.len(), catalog().len());
    for id in [
        "Enter",
        "NumpadEnter",
        "IntlBackslash",
        "F13",
        "F24",
        "Lang5",
        "NumLock",
        "Pause",
    ] {
        assert!(ids.contains(id));
    }
    let base: BTreeSet<_> = layout_ids(Layout::Compact87).collect();
    let full: BTreeSet<_> = layout_ids(Layout::Full104).collect();
    assert_eq!(
        (
            base.len(),
            full.difference(&base).count(),
            ids.difference(&full).count()
        ),
        (87, 17, 47)
    );
    for position in catalog() {
        let signal = KeySignal::new(position.scan, position.vk_hint.unwrap_or(0));
        if position.id == "Lang5" {
            assert_eq!(
                resolve_key(signal),
                KeyMatch::Ambiguous(KeyCode::Scan(0x76))
            );
        } else {
            assert_eq!(
                resolve_key(signal),
                KeyMatch::Known(position.id),
                "{position:?}"
            );
        }
        if let Some(command) = position.appcommand {
            assert_eq!(
                resolve_key(KeySignal::Command(command)),
                KeyMatch::Known(position.id)
            );
        }
    }
}

#[test]
fn scan_code_and_extension_outrank_layout_and_numlock() {
    for (scan, vk, id) in [
        (0x1e, 0x41, "KeyA"),
        (0x1e, 0x51, "KeyA"),
        (0x1c, 0x0d, "Enter"),
        (0xe01c, 0x0d, "NumpadEnter"),
        (0x4f, 0x23, "Numpad1"),
        (0xe04f, 0x23, "End"),
        (0x45, 0x13, "Pause"),
        (0x45, 0x90, "NumLock"),
        (0xe045, 0, "NumLock"),
        (0x76, 0x87, "F24"),
        (0xf1, 0x19, "Lang2"),
        (0xf2, 0x15, "Lang1"),
        (0x56, 0, "IntlBackslash"),
        (0x64, 0, "F13"),
        (0xe030, 0, "AudioVolumeUp"),
        (0, 0xaf, "AudioVolumeUp"),
        (0, 0x7c, "F13"),
    ] {
        assert_eq!(resolve_key(KeySignal::new(scan, vk)), KeyMatch::Known(id));
    }
    for (scan, vk) in [
        (0x45, 0),
        (0x76, 0),
        (0x76, 0x15),
        (0, 0x0d),
        (0, 0x15),
        (0, 0x10),
    ] {
        assert!(matches!(
            resolve_key(KeySignal::new(scan, vk)),
            KeyMatch::Ambiguous(_)
        ));
    }
    assert_eq!(
        resolve_key(KeySignal::new(0x6f, 0x41)),
        KeyMatch::Unknown(KeyCode::Scan(0x6f))
    );
    assert_eq!(resolve_key(KeySignal::new(0xff, 0)), KeyMatch::Ignored);
}

#[test]
fn message_bits_never_turn_repeat_or_command_into_release() {
    let extended = KeySignal::new(0xe01c, 0x0d);
    assert_eq!(KeyEvent::from_key(0x0d, 0x011c0001, true), Down(extended));
    assert_eq!(KeyEvent::from_key(0x0d, 0x411c0001, true), Repeat(extended));
    assert_eq!(KeyEvent::from_key(0x0d, 0xc11c0001, false), Up(extended));
    assert_eq!(
        KeyEvent::from_key(0xaf, 0x01000001, true),
        Down(KeySignal::new(0, 0xaf))
    );
    assert_eq!(KeyEvent::from_command(0x000a0003), Some(Command(10)));
    assert_eq!(KeyEvent::from_command(0x800a0000), None);
}

fn pair(keys: &mut KeyMap, scan: u16, vk: u8) {
    let key = KeySignal::new(scan, vk);
    keys.handle(Down(key));
    keys.handle(Up(key));
}

#[test]
fn extra_tile_is_reused() {
    let mut keys = KeyMap::default();
    for _ in 0..2 {
        pair(&mut keys, 0x64, 0x7c);
        pair(&mut keys, 0x6f, 0);
    }
    let volume = KeySignal::new(0xe030, 0xaf);
    keys.handle(Command(10));
    assert!(keys.held.is_empty());
    assert_eq!(keys.result().extra[0].result, Result::Observed);
    keys.handle(Down(volume));
    keys.handle(Command(10));
    assert!(keys.held.contains("AudioVolumeUp"));
    keys.handle(Up(volume));
    keys.handle(Command(10));
    let s = keys.result();
    assert_eq!(
        s.extra,
        vec![
            ExtraKey {
                id: "AudioVolumeUp".into(),
                result: Result::Passed
            },
            ExtraKey {
                id: "F13".into(),
                result: Result::Passed
            }
        ]
    );
    assert!(s.unknown_seen);
    assert_eq!(s.denominator(), 104);
    assert_eq!(
        keys.tiles(),
        vec![
            KeyMatch::Known("F13"),
            KeyMatch::Known("AudioVolumeUp"),
            KeyMatch::Unknown(KeyCode::Scan(0x6f))
        ]
    );
}

#[test]
fn separate_code_spaces_and_ambiguous_signals_are_not_keys() {
    let mut keys = KeyMap::default();
    for _ in 0..2 {
        for (scan, vk) in [(0x6f, 0), (0, 0x07), (0x76, 0), (0, 0), (0xff, 0)] {
            pair(&mut keys, scan, vk);
        }
    }
    assert_eq!(keys.tiles().len(), 4);
    assert!(keys.result().extra.is_empty());
    assert!(keys.result().passed.is_empty());
    assert!(keys.result().unknown_seen);
    pair(&mut keys, 0x76, 0x87);
    assert_eq!(keys.result().extra[0].id, "F24");
    keys.handle(Up(KeySignal::new(0xf2, 0x15)));
    assert_eq!(keys.result().extra[1].result, Result::Observed);
    assert!(keys.held.is_empty());
}

#[test]
fn hidden_numeric_results_move_without_duplicates() {
    let mut keys = KeyMap::default();
    pair(&mut keys, 0x1c, 0x0d);
    pair(&mut keys, 0xe01c, 0x0d);
    keys.mark("Numpad1", Mark::Stuck);
    keys.mark("Numpad2", Mark::Excluded);
    keys.mark("ContextMenu", Mark::Excluded);
    assert_eq!(keys.result().denominator(), 102);
    for _ in 0..3 {
        keys.set_layout(Layout::Compact87);
        pair(&mut keys, 0x56, 0xe2);
        let s = keys.result();
        assert_eq!(s.passed, ["Enter"]);
        assert_eq!(s.denominator(), 86);
        assert!(s.stuck.is_empty());
        assert_eq!(
            s.extra.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(),
            ["IntlBackslash", "Numpad1", "NumpadEnter"]
        );
        keys.set_layout(Layout::Full104);
        let s = keys.result();
        assert_eq!(s.passed, ["Enter", "NumpadEnter"]);
        assert_eq!(s.stuck, ["Numpad1"]);
        assert_eq!(s.excluded, ["ContextMenu", "Numpad2"]);
        assert_eq!(s.extra.len(), 1);
    }
}

#[test]
fn excluded_numpad_signal_survives_layout_changes_until_an_explicit_mark() {
    let id = "NumpadAdd";
    let plus = KeySignal::new(0x4e, 0x6b);
    for (mark, expected) in [
        (Mark::Retry, Result::Observed),
        (Mark::Failed, Result::Failed),
        (Mark::Stuck, Result::Stuck),
    ] {
        let mut keys = KeyMap::default();
        keys.mark(id, Mark::Excluded);
        keys.set_layout(Layout::Compact87);
        keys.handle(Repeat(plus));
        assert!(keys.tiles().is_empty());
        keys.handle(Down(plus));
        assert!(keys.held.contains(id));
        assert_eq!(keys.tiles(), [KeyMatch::Known(id)]);
        keys.handle(Up(plus));
        keys.handle(Blur);
        keys.set_layout(Layout::Full104);
        assert_eq!(keys.result().excluded, [id]);
        assert_eq!(keys.result().denominator(), 103);
        assert!(keys.tiles().is_empty());
        keys.set_layout(Layout::Compact87);
        assert_eq!(keys.selected, Some(KeyMatch::Known(id)));
        assert_eq!(keys.state(id), KeyState::Excluded);
        assert_eq!(keys.result().extra[0].result, Result::Observed);
        assert_eq!(keys.result().denominator(), 87);
        keys.handle(Down(plus));
        keys.mark(id, mark);
        assert!(keys.held.is_empty());
        keys.handle(Up(plus));
        assert_eq!(keys.result().extra[0].result, expected);
        pair(&mut keys, 0x4e, 0x6b);
        assert_eq!(
            keys.result().extra[0].result,
            if mark == Mark::Retry {
                Result::Passed
            } else {
                expected
            }
        );
        keys.set_layout(Layout::Full104);
        assert!(keys.result().excluded.is_empty());
        keys.mark(id, Mark::Excluded);
        keys.set_layout(Layout::Compact87);
        assert!(keys.tiles().is_empty());
    }
}
