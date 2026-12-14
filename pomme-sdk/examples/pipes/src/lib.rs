use pomme_sdk::blocks::{BlockQuery, Face};
use pomme_sdk::{block, mod_main};

use blocks::pipe::{Mode, State};

mod_main!("pomme.mod.json");

const PIPE: &str = "pipes:pipe";
const LAMP: &str = "redstone_lamp";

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
