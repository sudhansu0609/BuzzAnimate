//! **Number-pad keys, seen before egui merges them.**
//!
//! egui reports Num 4 and the top-row 4 as the same `Key::Num4` (and Num `*`
//! not at all), so a keymap that gives the two different jobs — Animate's does:
//! the eye scripts are on the number pad, the hand scripts on the top row —
//! cannot be matched through egui. The app sees the raw window event, where the
//! physical key tells them apart, and hands the presses to the UI crate here,
//! once a frame, as [`NumpadPress`]es.
//!
//! A press that no binding wants is simply left alone: its egui key then fires
//! the top-row binding as before, so a person with no number-pad bindings loses
//! nothing.

use crate::workspace::KeyChord;

/// One number-pad press, as the window saw it.
#[derive(Debug, Clone, PartialEq)]
pub struct NumpadPress {
    /// The key's name in a [`KeyChord`]: "0"–"9", "+", "-", "*", "/", "." or "=".
    pub key: &'static str,
    /// The modifiers held when it went down.
    pub modifiers: egui::Modifiers,
    /// The key egui-winit sent for the same press, if it sent one: digits give
    /// `Num0`–`Num9`, `+` `Plus`, `-` `Minus`, `/` `Slash`, `.` `Period`; `*`
    /// and `=` give none.
    pub egui_key: Option<egui::Key>,
}

fn frame_id() -> egui::Id {
    egui::Id::new("buzz_numpad_presses_this_frame")
}

/// Keep this frame's presses where [`take`] can find them. Call it every frame,
/// even with none, so last frame's never linger.
pub fn set_frame(ctx: &egui::Context, presses: Vec<NumpadPress>) {
    ctx.data_mut(|d| d.insert_temp(frame_id(), presses));
}

/// Remove and return the first press `accept` wants. When that press has an
/// egui key, the first pressed `Event::Key` for it is removed too, so the
/// top-row binding does not fire as well.
pub fn take(ctx: &egui::Context, accept: impl Fn(&NumpadPress) -> bool) -> Option<NumpadPress> {
    let press = ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<NumpadPress>>(frame_id());
        let at = list.iter().position(|p| accept(p))?;
        Some(list.remove(at))
    })?;
    if let Some(key) = press.egui_key {
        ctx.input_mut(|i| {
            if let Some(at) = i
                .events
                .iter()
                .position(|e| matches!(e, egui::Event::Key { key: k, pressed: true, .. } if *k == key))
            {
                i.events.remove(at);
            }
        });
    }
    Some(press)
}

/// The chord a press stands for: a number-pad chord with the modifiers held.
pub fn chord(press: &NumpadPress) -> KeyChord {
    let m = press.modifiers;
    KeyChord {
        command: m.command,
        ctrl: m.ctrl,
        alt: m.alt,
        shift: m.shift,
        numpad: true,
        key: press.key.to_string(),
    }
}
