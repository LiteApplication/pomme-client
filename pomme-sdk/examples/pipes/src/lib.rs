use pomme_sdk::blocks::{BlockQuery, Face};
use pomme_sdk::{block, mod_main};

use blocks::pipe::{Mode, State};
use blocks::rotor::State as RotorState;

mod_main!("pomme.mod.json");

const PIPE: &str = "pipes:pipe";
const LAMP: &str = "redstone_lamp";

const SIDES: [Face; 4] = [Face::North, Face::South, Face::West, Face::East];

/// The rotor's arm leans toward the pipes around it and its blades spin fast
/// above a lit lamp; the entity model reads both values.
#[block(rotor)]
fn rotor(query: &BlockQuery) -> RotorState {
    let tilt = SIDES
        .into_iter()
        .filter(|side| query.neighbour(*side).is_some_and(|next| next.is(PIPE)))
        .count();
    let lit = query
        .neighbour(Face::Down)
        .is_some_and(|below| below.is(LAMP) && below.property("lit") == Some("true"));
    RotorState {
        tilt: tilt as u8,
        speed: if lit { 4 } else { 1 },
    }
}

#[block(pipe)]
fn pipe(query: &BlockQuery) -> State {
    let arms = Face::ALL
        .into_iter()
        .enumerate()
        .filter(|(_, face)| {
            query
                .neighbour(*face)
                .is_some_and(|neighbour| neighbour.is(PIPE))
        })
        .fold(0u8, |bits, (index, _)| bits | (1 << index));
    let lit = query
        .neighbour(Face::Up)
        .is_some_and(|above| above.is(LAMP) && above.property("lit") == Some("true"));
    State {
        arms,
        glow: lit,
        mode: if arms.count_ones() > 2 {
            Mode::Ribbed
        } else {
            Mode::Plain
        },
    }
}
