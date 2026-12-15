//! UI-agnostic 2D position interpolation animations (used for column/item drag-reorder).

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Minimal UI-agnostic 2D point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point2D {
    pub x: f32,
    pub y: f32,
}

impl Point2D {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn distance_sq(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx * dx + dy * dy
    }

    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }
}

/// Minimal UI-agnostic 2D axis-aligned rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect2D {
    pub min: Point2D,
    pub max: Point2D,
}

impl Rect2D {
    #[inline]
    pub fn from_min_size(min: Point2D, width: f32, height: f32) -> Self {
        Self {
            min,
            max: Point2D::new(min.x + width, min.y + height),
        }
    }

    #[inline]
    pub fn width(self) -> f32 {
        self.max.x - self.min.x
    }

    #[inline]
    pub fn height(self) -> f32 {
        self.max.y - self.min.y
    }
}

/// Hàm nội suy đường cong làm chậm dần (Cubic Ease-Out).
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped).powi(3)
}

/// Lưu trữ thông tin một animation di chuyển 2D (Position Interpolation).
#[derive(Clone, Debug)]
pub struct MoveAnimation {
    pub from: Point2D,
    pub to: Point2D,
    pub start: Instant,
    pub duration: Duration,
}

impl MoveAnimation {
    pub fn new(from: Point2D, to: Point2D, duration: Duration, now: Instant) -> Self {
        Self {
            from,
            to,
            start: now,
            duration,
        }
    }

    #[inline]
    pub fn progress(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        let elapsed = now.saturating_duration_since(self.start);
        (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
    }

    #[inline]
    pub fn is_finished(&self, now: Instant) -> bool {
        self.progress(now) >= 1.0
    }

    pub fn current_pos(&self, now: Instant) -> Point2D {
        let t = ease_out_cubic(self.progress(now));
        self.from.lerp(self.to, t)
    }
}

/// Trình quản lý animation di chuyển vị trí cho các item trong Table hoặc List.
#[derive(Clone, Debug)]
pub struct MoveAnimationManager {
    animations: HashMap<String, MoveAnimation>,
    previous_rects: HashMap<String, Rect2D>,
    default_duration: Duration,
}

impl Default for MoveAnimationManager {
    fn default() -> Self {
        Self::new(Duration::from_millis(180))
    }
}

impl MoveAnimationManager {
    pub fn new(default_duration: Duration) -> Self {
        Self {
            animations: HashMap::new(),
            previous_rects: HashMap::new(),
            default_duration,
        }
    }

    pub fn reset(&mut self) {
        self.animations.clear();
        self.previous_rects.clear();
    }

    pub fn start(&mut self, id: &str, from: Point2D, to: Point2D, now: Instant) {
        if from.distance_sq(to) > 0.25 {
            self.animations.insert(
                id.to_string(),
                MoveAnimation::new(from, to, self.default_duration, now),
            );
        } else {
            self.animations.remove(id);
        }
    }

    pub fn visual_rect_2d(&self, id: &str, logical_rect: Rect2D, now: Instant) -> Rect2D {
        if let Some(anim) = self.animations.get(id) {
            Rect2D::from_min_size(
                anim.current_pos(now),
                logical_rect.width(),
                logical_rect.height(),
            )
        } else {
            logical_rect
        }
    }

    pub fn is_animating(&self, id: &str, now: Instant) -> bool {
        self.animations
            .get(id)
            .is_some_and(|anim| !anim.is_finished(now))
    }

    pub fn has_active_animations(&self, now: Instant) -> bool {
        self.animations.values().any(|anim| !anim.is_finished(now))
    }

    pub fn track_rect_2d(&mut self, id: &str, current_rect: Rect2D, now: Instant) -> Rect2D {
        let prev = self.previous_rects.get(id).copied();
        if let Some(prev_rect) = prev {
            let dist_sq = prev_rect.min.distance_sq(current_rect.min);
            if dist_sq > 0.25 {
                let from = if let Some(anim) = self.animations.get(id) {
                    anim.current_pos(now)
                } else {
                    prev_rect.min
                };
                self.start(id, from, current_rect.min, now);
            }
            if let Some(r) = self.previous_rects.get_mut(id) {
                *r = current_rect;
            }
        } else {
            self.previous_rects.insert(id.to_string(), current_rect);
        }
        self.visual_rect_2d(id, current_rect, now)
    }

    /// Prunes finished animations and returns `true` if any animation is still active.
    pub fn update_step(&mut self, now: Instant) -> bool {
        self.animations.retain(|_, anim| !anim.is_finished(now));
        !self.animations.is_empty()
    }
}
