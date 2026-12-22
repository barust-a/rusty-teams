//! A raised hand on a tile: the hand icon, and the place in the queue for other people.

use std::f32::consts::TAU;
use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::widgets::icon;
use crate::call::{CallModel, HAND_WAVE, Tile};
use crate::i18n::{tr, tr_with};
use crate::theme;

pub const HAND_BADGE: &str = "call/tile/raised-hand";
/// The widest turn of the waving hand, in radians (about 26 degrees).
const WAVE_TURN: f32 = 0.45;

pub struct RaisedHand {
    id: SharedString,
    place: Option<usize>,
    waving_since: Option<Instant>,
}

impl RaisedHand {
    pub fn of(model: &CallModel, tile: &Tile, now: Instant) -> Option<Self> {
        let rank = tile.hand?;
        Some(Self {
            id: format!("call-hand-{}", tile.mri).into(),
            place: Some(model.hand_position(rank)),
            waving_since: model.hand_waving_since(&tile.mri, now),
        })
    }

    pub fn own(model: &CallModel, now: Instant) -> Option<Self> {
        model.own_hand?;
        Some(Self {
            id: "call-own-hand".into(),
            place: None,
            waving_since: model.own_hand_waving_since(now),
        })
    }

    fn label(&self) -> String {
        match self.place {
            Some(place) => tr_with(
                "calls.chrome.hand_position",
                &[("position", &place.to_string())],
            ),
            None => tr("calls.chrome.hand_raised"),
        }
    }
}

/// Two swings that get smaller and end upright, in radians.
fn wave_turn(progress: f32) -> f32 {
    WAVE_TURN * (1. - progress) * (progress * 2. * TAU).sin()
}

/// An icon turns around its centre. This brings the wrist, at its bottom, back in place.
fn wrist_shift(size: f32, turn: f32) -> (f32, f32) {
    let wrist = size / 2.;
    (wrist * turn.sin(), wrist * (1. - turn.cos()))
}

fn hand_turned(size: f32, turn: f32) -> Transformation {
    let (x, y) = wrist_shift(size, turn);
    Transformation::rotate(radians(turn)).with_translation(point(px(x), px(y)))
}

/// A hand drawn in a new place goes on with its wave. Reduced motion starts at the end of it.
fn waving(hand: Icon, size: f32, since: Instant) -> AnyElement {
    hand.with_animation("wave", Animation::new(HAND_WAVE), move |hand, progress| {
        let elapsed = since.elapsed().as_secs_f32() / HAND_WAVE.as_secs_f32();
        hand.transform(hand_turned(size, wave_turn(progress.max(elapsed.min(1.)))))
    })
    .into_any_element()
}

pub fn hand_badge(hand: &RaisedHand, compact: bool) -> impl IntoElement + use<> {
    let dark = hsla(0., 0., 0.08, 1.);
    let (height, glyph, text) = if compact {
        (16., 11., 11.)
    } else {
        (24., 14., 12.)
    };
    let hand_icon = icon(IconName::Hand, glyph, dark);
    let label = hand.label();
    h_flex()
        .id(hand.id.clone())
        .debug_selector(|| HAND_BADGE.into())
        .role(Role::Image)
        .aria_label(label.clone())
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        .flex_none()
        .h(px(height))
        .min_w(px(height))
        .justify_center()
        .gap(px(3.))
        .items_center()
        .rounded_full()
        .bg(theme::amber())
        .text_color(dark)
        .text_size(px(text))
        .font_weight(FontWeight::SEMIBOLD)
        .child(match hand.waving_since {
            Some(since) => waving(hand_icon, glyph, since),
            None => hand_icon.into_any_element(),
        })
        .children(hand.place.map(|place| place.to_string()))
        .when(hand.place.is_some(), |badge| badge.px(px(height / 3.)))
}

#[cfg(test)]
mod tests {
    use super::{WAVE_TURN, wave_turn, wrist_shift};

    #[test]
    fn the_hand_waves_to_both_sides_and_ends_upright() {
        let turns: Vec<f32> = (0..=100)
            .map(|step| wave_turn(step as f32 / 100.))
            .collect();
        assert_eq!((turns[0], turns[100]), (0., 0.));
        assert!(turns.iter().any(|turn| *turn > 0.2));
        assert!(turns.iter().any(|turn| *turn < -0.2));
        assert!(turns.iter().all(|turn| turn.abs() <= WAVE_TURN));
    }

    #[test]
    fn the_wrist_stays_in_place_while_the_hand_turns() {
        for turn in [-0.4_f32, 0.2, 0.4] {
            let (x, y) = wrist_shift(14., turn);
            let turned = (-7. * turn.sin(), 7. * turn.cos());
            assert!((turned.0 + x).abs() < 0.001);
            assert!((turned.1 + y - 7.).abs() < 0.001);
        }
    }
}
