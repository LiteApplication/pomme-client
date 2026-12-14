use pomme_sdk::tooltip::{Food, FoodEffect};

pub const MAX_EXHAUSTION: f32 = 4.0;
const REGEN_EXHAUSTION_INCREMENT: f32 = 6.0;
const MAX_FOOD_LEVEL: i32 = 20;
const NATURAL_REGEN_FOOD_LEVEL: i32 = 18;
const REGENERATION: &str = "minecraft:regeneration";
const POISON: &str = "minecraft:poison";
const WITHER: &str = "minecraft:wither";
const HEARTS_PER_ROW: i32 = 10;
const FLASH_PERIOD_TICKS: u64 = 32;
const FLASH_STEP: f32 = 0.125;
const FLASH_MIN: f32 = -0.5;
const MAX_FLASH_ALPHA: f32 = 0.65;
const MAX_HEART_BARS: i32 = 1000;
const CREATIVE: u8 = 1;
const SPECTATOR: u8 = 3;

/// `Player.canEat`: invulnerable players always can.
#[must_use]
pub fn can_eat(food_level: u32, game_mode: u8, can_always_eat: bool) -> bool {
    matches!(game_mode, CREATIVE | SPECTATOR)
        || can_always_eat
        || i64::from(food_level) < i64::from(MAX_FOOD_LEVEL)
}

#[must_use]
pub fn is_rotten(food: &Food) -> bool {
    food.effects.iter().any(|effect| effect.harmful)
}

/// The pulsing alpha of the overlays at `ticks`: a triangle wave from -0.5 to
/// 1.5, clamped to 0..=1, then scaled to the maximum flash alpha.
#[must_use]
pub fn flash_alpha(ticks: u64) -> f32 {
    let phase = ticks % FLASH_PERIOD_TICKS;
    let half = FLASH_PERIOD_TICKS / 2;
    let rise = if phase <= half {
        phase
    } else {
        FLASH_PERIOD_TICKS - phase
    };
    (FLASH_MIN + rise as f32 * FLASH_STEP).clamp(0.0, 1.0) * MAX_FLASH_ALPHA
}

/// The health the player would regain from natural regeneration while the
/// food level stays at 18 or more, then from a food's regeneration effect.
#[must_use]
pub fn estimated_health_increment(
    health: f32,
    max_health: f32,
    food_level: u32,
    saturation: f32,
    exhaustion: f32,
    food: &Food,
) -> f32 {
    if health >= max_health {
        return 0.0;
    }
    let level =
        (i32::try_from(food_level).unwrap_or(MAX_FOOD_LEVEL) + food.nutrition).min(MAX_FOOD_LEVEL);
    let mut increment = 0.0;
    if level >= NATURAL_REGEN_FOOD_LEVEL {
        let saturation = (saturation + food.saturation).min(level as f32);
        increment = natural_regeneration(level, saturation, exhaustion);
    }
    increment + regeneration_effect_health(&food.effects)
}

fn regeneration_effect_health(effects: &[FoodEffect]) -> f32 {
    effects
        .iter()
        .find(|effect| effect.id == REGENERATION)
        .map_or(0.0, |effect| {
            let interval = (50_i32
                .checked_shr(effect.amplifier.unsigned_abs())
                .unwrap_or(0))
            .max(1);
            (effect.duration / interval) as f32
        })
}

fn natural_regeneration(mut food_level: i32, mut saturation: f32, mut exhaustion: f32) -> f32 {
    let mut health = 0.0;
    if !exhaustion.is_finite() || !saturation.is_finite() {
        return health;
    }
    while food_level >= NATURAL_REGEN_FOOD_LEVEL {
        while exhaustion > MAX_EXHAUSTION {
            exhaustion -= MAX_EXHAUSTION;
            if saturation > 0.0 {
                saturation = (saturation - 1.0).max(0.0);
            } else {
                food_level -= 1;
            }
        }
        if food_level >= MAX_FOOD_LEVEL && saturation > f32::MIN_POSITIVE {
            let limited = saturation.min(REGEN_EXHAUSTION_INCREMENT);
            let until_above_max = MAX_EXHAUSTION.next_up() - exhaustion;
            let iterations = ((until_above_max / limited).ceil() as i32).max(1) as f32;
            health += limited / REGEN_EXHAUSTION_INCREMENT * iterations;
            exhaustion += limited * iterations;
        } else if food_level >= NATURAL_REGEN_FOOD_LEVEL {
            health += 1.0;
            exhaustion += REGEN_EXHAUSTION_INCREMENT;
        }
    }
    health
}

/// Whether a held food's health gain is worth showing: only while the player
/// is not regenerating, poisoned or withering, and not already above the
/// natural regeneration level.
#[must_use]
pub fn shows_estimated_health(food_level: u32, effect_ids: &[&str]) -> bool {
    food_level < NATURAL_REGEN_FOOD_LEVEL as u32
        && ![REGENERATION, POISON, WITHER]
            .iter()
            .any(|blocked| effect_ids.contains(blocked))
}

/// Where heart `index` sits relative to the health bar's top left.
#[must_use]
pub fn heart_offsets(max_health: f32, absorption: f32) -> Vec<(i32, i32)> {
    let bars = ((max_health + absorption.ceil()) / 2.0).ceil();
    if !bars.is_finite() || !(0.0..=MAX_HEART_BARS as f32).contains(&bars) {
        return Vec::new();
    }
    let bars = bars as i32;
    let rows = (bars + HEARTS_PER_ROW - 1) / HEARTS_PER_ROW;
    let row_height = (10 - (rows - 2)).max(3);
    (0..bars)
        .map(|i| (i % HEARTS_PER_ROW * 8, -(i / HEARTS_PER_ROW * row_height)))
        .collect()
}

/// The outline colors of a tooltip hunger icon, ARGB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoodOutline {
    Negative,
    Normal,
    Partial,
    Missing,
}

impl FoodOutline {
    #[must_use]
    pub fn of(food_hunger: i32, i: i32) -> Self {
        if food_hunger < 0 {
            Self::Negative
        } else if food_hunger > i + 1 {
            Self::Normal
        } else if food_hunger == i + 1 {
            Self::Partial
        } else {
            Self::Missing
        }
    }

    #[must_use]
    pub const fn argb(self) -> u32 {
        match self {
            Self::Negative => 0xFFFF_FFFF,
            Self::Normal => 0xFF00_0000,
            Self::Partial => 0xFF88_3614,
            Self::Missing => 0x809E_0000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn food(nutrition: i32, saturation: f32, effects: Vec<FoodEffect>) -> Food {
        Food {
            nutrition,
            saturation,
            can_always_eat: false,
            effects,
        }
    }

    fn effect(id: &str, amplifier: i32, duration: i32, harmful: bool) -> FoodEffect {
        FoodEffect {
            id: id.into(),
            amplifier,
            duration,
            harmful,
        }
    }

    #[test]
    fn invulnerable_players_and_always_edible_foods_can_eat_when_full() {
        assert!(!can_eat(20, 0, false));
        assert!(can_eat(19, 0, false));
        assert!(can_eat(20, 0, true));
        assert!(can_eat(20, 1, false));
        assert!(can_eat(20, 3, false));
    }

    #[test]
    fn a_food_with_a_harmful_effect_is_rotten() {
        assert!(is_rotten(&food(
            2,
            0.0,
            vec![effect("minecraft:hunger", 0, 600, true)]
        )));
        assert!(!is_rotten(&food(
            2,
            0.0,
            vec![effect("minecraft:regeneration", 0, 100, false)]
        )));
        assert!(!is_rotten(&food(2, 0.0, vec![])));
    }

    #[test]
    fn the_flash_is_a_clamped_triangle_wave() {
        assert_eq!(flash_alpha(0), 0.0);
        assert_eq!(flash_alpha(4), 0.0);
        assert_eq!(flash_alpha(8), 0.5 * MAX_FLASH_ALPHA);
        assert_eq!(flash_alpha(16), MAX_FLASH_ALPHA);
        assert_eq!(flash_alpha(24), 0.5 * MAX_FLASH_ALPHA);
        assert_eq!(flash_alpha(FLASH_PERIOD_TICKS), flash_alpha(0));
    }

    #[test]
    fn natural_regeneration_counts_the_hearts_until_the_food_runs_out() {
        assert_eq!(natural_regeneration(20, 0.0, 0.0), 3.0);
        assert_eq!(natural_regeneration(17, 0.0, 0.0), 0.0);
        assert_eq!(natural_regeneration(20, f32::NAN, 0.0), 0.0);
        assert!(natural_regeneration(20, 6.0, 0.0) > 3.0);
    }

    #[test]
    fn a_full_health_bar_expects_no_gain() {
        let apple = food(4, 2.4, vec![]);
        assert_eq!(
            estimated_health_increment(20.0, 20.0, 10, 0.0, 0.0, &apple),
            0.0
        );
        assert_eq!(
            estimated_health_increment(10.0, 20.0, 10, 0.0, 0.0, &apple),
            0.0
        );
        assert!(estimated_health_increment(10.0, 20.0, 16, 0.0, 0.0, &apple) > 0.0);
    }

    #[test]
    fn a_regeneration_effect_adds_a_heart_per_tick_interval() {
        let golden = food(4, 9.6, vec![effect(REGENERATION, 1, 100, false)]);
        assert_eq!(regeneration_effect_health(&golden.effects), 4.0);
        let slow = [effect(REGENERATION, 0, 100, false)];
        assert_eq!(regeneration_effect_health(&slow), 2.0);
        assert_eq!(
            regeneration_effect_health(&[effect("minecraft:speed", 0, 100, false)]),
            0.0
        );
    }

    #[test]
    fn health_is_estimated_only_without_a_regenerating_effect() {
        assert!(shows_estimated_health(10, &[]));
        assert!(!shows_estimated_health(18, &[]));
        assert!(!shows_estimated_health(10, &["minecraft:poison"]));
        assert!(!shows_estimated_health(10, &["minecraft:wither"]));
        assert!(!shows_estimated_health(10, &["minecraft:regeneration"]));
        assert!(shows_estimated_health(10, &["minecraft:speed"]));
    }

    #[test]
    fn hearts_wrap_into_rows_that_tighten_with_more_rows() {
        let one_row = heart_offsets(20.0, 0.0);
        assert_eq!(one_row.len(), 10);
        assert_eq!(one_row[9], (72, 0));
        let three_rows = heart_offsets(20.0, 20.0);
        assert_eq!(three_rows.len(), 20);
        assert_eq!(three_rows[10], (0, -10));
        let many = heart_offsets(200.0, 0.0);
        assert_eq!(many[99], (72, -27));
        assert!(heart_offsets(f32::INFINITY, 0.0).is_empty());
        assert!(heart_offsets(1e9, 0.0).is_empty());
    }

    #[test]
    fn the_tooltip_outline_tells_full_partial_and_missing_icons_apart() {
        assert_eq!(FoodOutline::of(-2, 0), FoodOutline::Negative);
        assert_eq!(FoodOutline::of(4, 0), FoodOutline::Normal);
        assert_eq!(FoodOutline::of(1, 0), FoodOutline::Partial);
        assert_eq!(FoodOutline::of(2, 2), FoodOutline::Missing);
    }
}
