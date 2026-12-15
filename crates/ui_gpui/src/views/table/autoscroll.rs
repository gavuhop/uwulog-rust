//! Pure GPUI Middle-Mouse Autoscroll math & visual anchor (Stage 3).

use crate::theme::GpuiTheme;
use gpui::{div, px, AnyElement, IntoElement, ParentElement, Styled};

pub const DEADZONE: f32 = 10.0;
const MAX_AUTOSCROLL_SPEED: f32 = 120.0;
const DIRECTION_RATIO_THRESHOLD: f32 = 2.4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AutoScrollState {
    pub origin_x: f32,
    pub origin_y: f32,
    pub is_holding: bool,
    pub max_displacement: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AutoScrollOutput {
    pub delta_x: f32,
    pub delta_y: f32,
    pub is_active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoScrollDirection {
    Idle,
    North,
    South,
    East,
    West,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

impl AutoScrollState {
    /// Begins an autoscroll session anchored at `(origin_x, origin_y)`.
    pub fn begin(origin_x: f32, origin_y: f32) -> Self {
        Self {
            origin_x,
            origin_y,
            is_holding: true,
            max_displacement: 0.0,
        }
    }

    /// Computes scroll delta for the current pointer position and updates peak displacement.
    pub fn step(&mut self, pointer_x: f32, pointer_y: f32) -> AutoScrollOutput {
        let dx = pointer_x - self.origin_x;
        let dy = pointer_y - self.origin_y;
        let dist = dx.hypot(dy);
        if dist.is_finite() && dist > self.max_displacement {
            self.max_displacement = dist;
        }
        AutoScrollOutput {
            delta_x: calc_autoscroll_speed(dx),
            delta_y: calc_autoscroll_speed(dy),
            is_active: true,
        }
    }
}

/// Computes smooth autoscroll velocity from pointer displacement with deadzone and acceleration,
/// matching the `egui` differential oracle (`crates/ui_gui/src/views/table/autoscroll.rs`).
pub fn calc_autoscroll_speed(diff: f32) -> f32 {
    if !diff.is_finite() || diff.abs() <= DEADZONE {
        0.0
    } else {
        let d = diff - diff.signum() * DEADZONE;
        let norm = (d / 25.0).abs();
        let speed = d.signum() * (norm * 2.0 + norm * norm * 0.4);
        speed.clamp(-MAX_AUTOSCROLL_SPEED, MAX_AUTOSCROLL_SPEED)
    }
}

/// Classifies `(speed_x, speed_y)` into one of 8 compass directions or [`AutoScrollDirection::Idle`].
pub fn pick_autoscroll_direction(speed_x: f32, speed_y: f32) -> AutoScrollDirection {
    let sx = if speed_x.is_finite() { speed_x } else { 0.0 };
    let sy = if speed_y.is_finite() { speed_y } else { 0.0 };

    if sx == 0.0 && sy == 0.0 {
        AutoScrollDirection::Idle
    } else if sx.abs() > sy.abs() * DIRECTION_RATIO_THRESHOLD {
        if sx > 0.0 {
            AutoScrollDirection::East
        } else {
            AutoScrollDirection::West
        }
    } else if sy.abs() > sx.abs() * DIRECTION_RATIO_THRESHOLD {
        if sy > 0.0 {
            AutoScrollDirection::South
        } else {
            AutoScrollDirection::North
        }
    } else if sx > 0.0 && sy > 0.0 {
        AutoScrollDirection::SouthEast
    } else if sx > 0.0 && sy < 0.0 {
        AutoScrollDirection::NorthEast
    } else if sx < 0.0 && sy > 0.0 {
        AutoScrollDirection::SouthWest
    } else if sx < 0.0 && sy < 0.0 {
        AutoScrollDirection::NorthWest
    } else {
        AutoScrollDirection::Idle
    }
}

/// Renders the visual middle-mouse autoscroll center anchor indicator at `(origin_x, origin_y)`.
pub fn render_autoscroll_anchor(origin_x: f32, origin_y: f32, theme: &GpuiTheme) -> AnyElement {
    render_autoscroll_anchor_with_direction(origin_x, origin_y, AutoScrollDirection::Idle, theme)
}

/// Renders the visual autoscroll anchor highlighting active cardinal/diagonal directions.
pub fn render_autoscroll_anchor_with_direction(
    origin_x: f32,
    origin_y: f32,
    direction: AutoScrollDirection,
    theme: &GpuiTheme,
) -> AnyElement {
    let ox = if origin_x.is_finite() { origin_x } else { 0.0 };
    let oy = if origin_y.is_finite() { origin_y } else { 0.0 };

    let up_active = matches!(
        direction,
        AutoScrollDirection::North
            | AutoScrollDirection::NorthEast
            | AutoScrollDirection::NorthWest
    );
    let down_active = matches!(
        direction,
        AutoScrollDirection::South
            | AutoScrollDirection::SouthEast
            | AutoScrollDirection::SouthWest
    );
    let left_active = matches!(
        direction,
        AutoScrollDirection::West | AutoScrollDirection::NorthWest | AutoScrollDirection::SouthWest
    );
    let right_active = matches!(
        direction,
        AutoScrollDirection::East | AutoScrollDirection::NorthEast | AutoScrollDirection::SouthEast
    );
    let any_active = direction != AutoScrollDirection::Idle;

    let disc_size = 30.0;
    let half = disc_size * 0.5;
    let border_color = if any_active {
        theme.text.accent.opacity(0.6)
    } else {
        theme.borders.border_subtle
    };
    let center_color = if any_active {
        theme.text.accent
    } else {
        theme.text.primary.opacity(0.75)
    };
    let active_pip = theme.text.accent;
    let idle_pip = theme.text.muted.opacity(0.75);

    div()
        .absolute()
        .left(px((ox - half).max(0.0)))
        .top(px((oy - half).max(0.0)))
        .w(px(disc_size))
        .h(px(disc_size))
        .rounded_full()
        .bg(theme.surfaces.mantle.opacity(0.92))
        .border_1()
        .border_color(border_color)
        .flex()
        .items_center()
        .justify_center()
        // Center dot
        .child(div().w(px(4.0)).h(px(4.0)).rounded_full().bg(center_color))
        // North indicator
        .child(
            div()
                .absolute()
                .top(px(3.0))
                .left(px(half - 2.5))
                .w(px(5.0))
                .h(px(3.0))
                .rounded(px(1.5))
                .bg(if up_active { active_pip } else { idle_pip }),
        )
        // South indicator
        .child(
            div()
                .absolute()
                .bottom(px(3.0))
                .left(px(half - 2.5))
                .w(px(5.0))
                .h(px(3.0))
                .rounded(px(1.5))
                .bg(if down_active { active_pip } else { idle_pip }),
        )
        // West indicator
        .child(
            div()
                .absolute()
                .left(px(3.0))
                .top(px(half - 2.5))
                .w(px(3.0))
                .h(px(5.0))
                .rounded(px(1.5))
                .bg(if left_active { active_pip } else { idle_pip }),
        )
        // East indicator
        .child(
            div()
                .absolute()
                .right(px(3.0))
                .top(px(half - 2.5))
                .w(px(3.0))
                .h(px(5.0))
                .rounded(px(1.5))
                .bg(if right_active { active_pip } else { idle_pip }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::core_theme_to_gpui;
    use uwu_ui_core::theme::presets;

    #[test]
    fn autoscroll_speed_and_all_compass_directions() {
        assert_eq!(calc_autoscroll_speed(0.0), 0.0);
        assert_eq!(calc_autoscroll_speed(DEADZONE), 0.0);
        assert_eq!(calc_autoscroll_speed(-DEADZONE), 0.0);
        assert_eq!(calc_autoscroll_speed(f32::NAN), 0.0);
        assert!(calc_autoscroll_speed(DEADZONE + 25.0) > 0.0);
        assert_eq!(
            calc_autoscroll_speed(DEADZONE + 25.0),
            -calc_autoscroll_speed(-(DEADZONE + 25.0))
        );
        assert_eq!(calc_autoscroll_speed(9_999.0), MAX_AUTOSCROLL_SPEED);
        assert_eq!(calc_autoscroll_speed(-9_999.0), -MAX_AUTOSCROLL_SPEED);

        assert_eq!(
            pick_autoscroll_direction(0.0, 0.0),
            AutoScrollDirection::Idle
        );
        assert_eq!(
            pick_autoscroll_direction(0.0, -10.0),
            AutoScrollDirection::North
        );
        assert_eq!(
            pick_autoscroll_direction(0.0, 10.0),
            AutoScrollDirection::South
        );
        assert_eq!(
            pick_autoscroll_direction(10.0, 0.0),
            AutoScrollDirection::East
        );
        assert_eq!(
            pick_autoscroll_direction(-10.0, 0.0),
            AutoScrollDirection::West
        );
        assert_eq!(
            pick_autoscroll_direction(8.0, -8.0),
            AutoScrollDirection::NorthEast
        );
        assert_eq!(
            pick_autoscroll_direction(-8.0, -8.0),
            AutoScrollDirection::NorthWest
        );
        assert_eq!(
            pick_autoscroll_direction(8.0, 8.0),
            AutoScrollDirection::SouthEast
        );
        assert_eq!(
            pick_autoscroll_direction(-8.0, 8.0),
            AutoScrollDirection::SouthWest
        );

        let theme = core_theme_to_gpui(&presets::nord_dimmed());
        let mut st = AutoScrollState::begin(120.0, 140.0);
        let out = st.step(120.0, 190.0);
        assert!(out.is_active && out.delta_y > 0.0);
        let _el = render_autoscroll_anchor_with_direction(
            st.origin_x,
            st.origin_y,
            pick_autoscroll_direction(out.delta_x, out.delta_y),
            &theme,
        );
    }
}
