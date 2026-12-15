//! The client's estimate of the local player's food exhaustion. The server
//! keeps the real value and never sends it, so the estimate replays what
//! vanilla adds to it from what the client sees: `ServerPlayer`'s movement
//! statistics, jumping, attacking, breaking blocks, taking damage and
//! `FoodData.tick`'s natural regeneration.

use crate::player::is_survival;

/// `FoodData.tick`: the exhaustion above which a food point goes.
const FOOD_EXHAUSTION_LIMIT: f32 = 4.0;
/// `FoodData.addExhaustion`'s cap.
const MAX_EXHAUSTION: f32 = 40.0;
const SPRINT_EXHAUSTION_PER_CM: f32 = 0.1 * 0.01;
const WATER_EXHAUSTION_PER_CM: f32 = 0.01 * 0.01;
const SPRINT_JUMP_EXHAUSTION: f32 = 0.2;
const JUMP_EXHAUSTION: f32 = 0.05;
/// `Player.attack` and `Player.causeFoodExhaustion(0.1F)` after a hit.
pub const ATTACK_EXHAUSTION: f32 = 0.1;
/// `Block.playerDestroy`.
pub const BREAK_EXHAUSTION: f32 = 0.005;
/// `DamageType.exhaustion` of the damage types that have the usual value.
pub const DAMAGE_EXHAUSTION: f32 = 0.1;
const FAST_REGEN_TICKS: u32 = 10;
const SLOW_REGEN_TICKS: u32 = 80;
const SLOW_REGEN_EXHAUSTION: f32 = 6.0;
const FAST_REGEN_SATURATION_CAP: f32 = 6.0;
const FAST_REGEN_FOOD: u32 = 20;
const SLOW_REGEN_FOOD: u32 = 18;
const CENTIMETERS_PER_BLOCK: f32 = 100.0;

/// Where the player moved in a tick and what it was doing, as
/// `ServerPlayer.checkMovementStatistics` tells the cases apart.
#[derive(Debug, Clone, Copy, Default)]
pub struct Travel {
    pub dx: f64,
    pub dy: f64,
    pub dz: f64,
    pub passenger: bool,
    pub swimming: bool,
    pub eyes_in_water: bool,
    pub in_water: bool,
    pub on_climbable: bool,
    pub on_ground: bool,
    pub sprinting: bool,
}

/// What `FoodData.tick` reads besides the exhaustion.
#[derive(Debug, Clone, Copy)]
pub struct Food {
    pub level: u32,
    pub saturation: f32,
    pub hurt: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ExhaustionEstimate {
    exhaustion: f32,
    regeneration_ticks: u32,
}

impl ExhaustionEstimate {
    #[must_use]
    pub const fn value(self) -> f32 {
        self.exhaustion
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// `Player.causeFoodExhaustion` and `FoodData.addExhaustion`: creative and
    /// spectator players are invulnerable and gain none.
    pub fn add(&mut self, game_mode: u8, amount: f32) {
        if is_survival(game_mode) {
            self.exhaustion = (self.exhaustion + amount).min(MAX_EXHAUSTION);
        }
    }

    pub fn jumped(&mut self, game_mode: u8, sprinting: bool) {
        self.add(
            game_mode,
            if sprinting {
                SPRINT_JUMP_EXHAUSTION
            } else {
                JUMP_EXHAUSTION
            },
        );
    }

    /// `ServerPlayer.checkMovementStatistics`: swimming and water travel and
    /// sprinting on the ground cost exhaustion, walking and sneaking cost none.
    pub fn travelled(&mut self, game_mode: u8, travel: Travel) {
        let Travel { dx, dy, dz, .. } = travel;
        if travel.passenger || (dx == 0.0 && dy == 0.0 && dz == 0.0) {
            return;
        }
        let centimeters = |squared: f64| (squared.sqrt() as f32 * CENTIMETERS_PER_BLOCK).round();
        let amount = if travel.swimming || travel.eyes_in_water {
            WATER_EXHAUSTION_PER_CM * centimeters(dx * dx + dy * dy + dz * dz)
        } else if travel.in_water {
            WATER_EXHAUSTION_PER_CM * centimeters(dx * dx + dz * dz)
        } else if !travel.on_climbable && travel.on_ground && travel.sprinting {
            SPRINT_EXHAUSTION_PER_CM * centimeters(dx * dx + dz * dz)
        } else {
            0.0
        };
        self.add(game_mode, amount);
    }

    /// `FoodData.tick`, once a tick: the exhaustion above its limit costs a
    /// food point, and natural regeneration costs exhaustion.
    // TODO: `NATURAL_HEALTH_REGENERATION` is taken to be on, and the saturation
    // and food it takes away reach the player in the server's next health
    // packet.
    pub fn tick(&mut self, game_mode: u8, food: Food) {
        if self.exhaustion > FOOD_EXHAUSTION_LIMIT {
            self.exhaustion -= FOOD_EXHAUSTION_LIMIT;
        }
        if food.saturation > 0.0 && food.hurt && food.level >= FAST_REGEN_FOOD {
            self.regeneration_ticks += 1;
            if self.regeneration_ticks >= FAST_REGEN_TICKS {
                self.add(game_mode, food.saturation.min(FAST_REGEN_SATURATION_CAP));
                self.regeneration_ticks = 0;
            }
        } else if food.level >= SLOW_REGEN_FOOD && food.hurt {
            self.regeneration_ticks += 1;
            if self.regeneration_ticks >= SLOW_REGEN_TICKS {
                self.add(game_mode, SLOW_REGEN_EXHAUSTION);
                self.regeneration_ticks = 0;
            }
        } else {
            self.regeneration_ticks = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SURVIVAL: u8 = 0;
    const CREATIVE: u8 = 1;
    const FED: Food = Food {
        level: 20,
        saturation: 5.0,
        hurt: false,
    };

    fn sprint(distance: f64) -> Travel {
        Travel {
            dx: distance,
            on_ground: true,
            sprinting: true,
            ..Travel::default()
        }
    }

    #[test]
    fn sprinting_a_block_costs_a_tenth() {
        let mut estimate = ExhaustionEstimate::default();
        estimate.travelled(SURVIVAL, sprint(1.0));
        assert!((estimate.value() - 0.1).abs() < 1.0e-6);
    }

    #[test]
    fn walking_and_riding_cost_nothing() {
        let mut estimate = ExhaustionEstimate::default();
        let walk = Travel {
            sprinting: false,
            ..sprint(5.0)
        };
        estimate.travelled(SURVIVAL, walk);
        estimate.travelled(
            SURVIVAL,
            Travel {
                passenger: true,
                ..sprint(5.0)
            },
        );
        assert_eq!(estimate.value(), 0.0);
    }

    #[test]
    fn swimming_costs_by_the_full_distance_and_wading_by_the_horizontal_one() {
        let mut swim = ExhaustionEstimate::default();
        swim.travelled(
            SURVIVAL,
            Travel {
                dy: 1.0,
                swimming: true,
                ..Travel::default()
            },
        );
        assert!((swim.value() - 0.01).abs() < 1.0e-6);
        let mut wade = ExhaustionEstimate::default();
        wade.travelled(
            SURVIVAL,
            Travel {
                dy: 1.0,
                in_water: true,
                ..Travel::default()
            },
        );
        assert_eq!(wade.value(), 0.0);
    }

    #[test]
    fn jumping_costs_more_while_sprinting() {
        let mut estimate = ExhaustionEstimate::default();
        estimate.jumped(SURVIVAL, false);
        estimate.jumped(SURVIVAL, true);
        assert!((estimate.value() - 0.25).abs() < 1.0e-6);
    }

    #[test]
    fn creative_players_gain_none() {
        let mut estimate = ExhaustionEstimate::default();
        estimate.jumped(CREATIVE, true);
        estimate.add(CREATIVE, ATTACK_EXHAUSTION);
        estimate.tick(CREATIVE, FED);
        assert_eq!(estimate.value(), 0.0);
    }

    #[test]
    fn exhaustion_is_capped_and_a_food_point_goes_above_four() {
        let mut estimate = ExhaustionEstimate::default();
        estimate.add(SURVIVAL, 100.0);
        assert_eq!(estimate.value(), MAX_EXHAUSTION);
        estimate.tick(SURVIVAL, FED);
        assert_eq!(estimate.value(), MAX_EXHAUSTION - FOOD_EXHAUSTION_LIMIT);
    }

    #[test]
    fn a_hurt_well_fed_player_spends_its_saturation_every_ten_ticks() {
        let mut estimate = ExhaustionEstimate::default();
        let hurt = Food { hurt: true, ..FED };
        for _ in 0..FAST_REGEN_TICKS - 1 {
            estimate.tick(SURVIVAL, hurt);
        }
        assert_eq!(estimate.value(), 0.0);
        estimate.tick(SURVIVAL, hurt);
        assert_eq!(estimate.value(), 5.0);
    }

    #[test]
    fn a_hurt_player_without_saturation_regenerates_slowly() {
        let mut estimate = ExhaustionEstimate::default();
        let hurt = Food {
            level: 18,
            saturation: 0.0,
            hurt: true,
        };
        for _ in 0..SLOW_REGEN_TICKS {
            estimate.tick(SURVIVAL, hurt);
        }
        assert_eq!(estimate.value(), SLOW_REGEN_EXHAUSTION);
        estimate.tick(SURVIVAL, hurt);
        assert_eq!(
            estimate.value(),
            SLOW_REGEN_EXHAUSTION - FOOD_EXHAUSTION_LIMIT
        );
    }

    #[test]
    fn an_unhurt_player_restarts_the_regeneration_timer() {
        let mut estimate = ExhaustionEstimate::default();
        let hurt = Food { hurt: true, ..FED };
        for _ in 0..FAST_REGEN_TICKS - 1 {
            estimate.tick(SURVIVAL, hurt);
        }
        estimate.tick(SURVIVAL, FED);
        estimate.tick(SURVIVAL, hurt);
        assert_eq!(estimate.value(), 0.0);
    }
}
