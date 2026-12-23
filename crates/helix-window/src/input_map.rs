//! Pure translation helpers from `winit` input events to `helix-runtime::InputEvent`.

use helix_runtime::{KeyCode, Modifiers, MouseButton, ScrollDelta};
use winit::event::{MouseButton as WinitButton, MouseScrollDelta};
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Pixels scrolled per discrete mouse-wheel line notch.
pub const LINE_SCROLL_PX: f32 = 40.0;

/// Converts a `winit` mouse button into a platform-agnostic [`MouseButton`].
pub fn map_mouse_button(button: WinitButton) -> MouseButton {
    match button {
        WinitButton::Left => MouseButton::Left,
        WinitButton::Right => MouseButton::Right,
        WinitButton::Middle => MouseButton::Middle,
        WinitButton::Back => MouseButton::Other(4),
        WinitButton::Forward => MouseButton::Other(5),
        WinitButton::Other(id) => MouseButton::Other(id),
    }
}

/// Converts `winit` modifier bitflags into [`Modifiers`].
pub fn map_modifiers(state: ModifiersState) -> Modifiers {
    Modifiers {
        shift: state.shift_key(),
        ctrl: state.control_key(),
        alt: state.alt_key(),
        logo: state.super_key(),
    }
}

/// Converts a `winit` logical key into [`KeyCode`].
pub fn map_key(key: &Key) -> KeyCode {
    match key {
        Key::Character(s) => KeyCode::Character(s.to_string()),
        Key::Named(NamedKey::Enter) => KeyCode::Enter,
        Key::Named(NamedKey::Backspace) => KeyCode::Backspace,
        Key::Named(NamedKey::Delete) => KeyCode::Delete,
        Key::Named(NamedKey::Escape) => KeyCode::Escape,
        Key::Named(NamedKey::Tab) => KeyCode::Tab,
        Key::Named(NamedKey::Space) => KeyCode::Space,
        Key::Named(NamedKey::ArrowUp) => KeyCode::ArrowUp,
        Key::Named(NamedKey::ArrowDown) => KeyCode::ArrowDown,
        Key::Named(NamedKey::ArrowLeft) => KeyCode::ArrowLeft,
        Key::Named(NamedKey::ArrowRight) => KeyCode::ArrowRight,
        Key::Named(NamedKey::Home) => KeyCode::Home,
        Key::Named(NamedKey::End) => KeyCode::End,
        Key::Named(NamedKey::PageUp) => KeyCode::PageUp,
        Key::Named(NamedKey::PageDown) => KeyCode::PageDown,
        Key::Named(NamedKey::F5) => KeyCode::F5,
        _ => KeyCode::Other,
    }
}

/// Converts a `winit` wheel delta into document CSS scroll pixels.
///
/// Positive `winit` Y delta means scroll-up, so signs are inverted so positive `dy`
/// advances the document viewport downward.
pub fn map_scroll_delta(delta: MouseScrollDelta) -> ScrollDelta {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => ScrollDelta {
            dx: -x * LINE_SCROLL_PX,
            dy: -y * LINE_SCROLL_PX,
        },
        MouseScrollDelta::PixelDelta(pos) => ScrollDelta {
            dx: -(pos.x as f32),
            dy: -(pos.y as f32),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::dpi::PhysicalPosition;

    #[test]
    fn maps_keys_modifiers_and_inverts_wheel_direction() {
        assert_eq!(map_key(&Key::Named(NamedKey::Enter)), KeyCode::Enter);
        assert_eq!(map_key(&Key::Named(NamedKey::F5)), KeyCode::F5);
        assert_eq!(
            map_key(&Key::Character("l".into())),
            KeyCode::Character(String::from("l"))
        );

        let mods = map_modifiers(ModifiersState::CONTROL | ModifiersState::SHIFT);
        assert!(mods.ctrl && mods.shift && !mods.alt);

        let line = map_scroll_delta(MouseScrollDelta::LineDelta(0.0, -3.0));
        assert!((line.dy - 120.0).abs() < 1e-4);

        let px = map_scroll_delta(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
            10.0, 25.0,
        )));
        assert!((px.dx + 10.0).abs() < 1e-4);
        assert!((px.dy + 25.0).abs() < 1e-4);
    }
}
