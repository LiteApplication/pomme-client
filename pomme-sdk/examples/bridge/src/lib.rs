//! A bridge for a test server: it sends `bridge:sync` with one line per block,
//! `<block>;<first state>;<property>=<value>,<value>|<property>=...`, or per item,
//! `item <item> <id>`, and the bridge binds each. A loader's bridge does the same from its own registry
//! sync packets.

use pomme_sdk::network::ClientPlayNetworking;
use pomme_sdk::registry::{bind_block, bind_item};
use pomme_sdk::{lifecycle, mod_main, warn};

mod_main!("pomme.mod.json");

struct Line<'a> {
    block: &'a str,
    first_state: u32,
    properties: Vec<(&'a str, Vec<&'a str>)>,
}

fn parse_item(line: &str) -> Option<(&str, u32)> {
    let (item, id) = line.strip_prefix("item ")?.split_once(' ')?;
    Some((item, id.parse().ok()?))
}

fn parse(line: &str) -> Option<Line<'_>> {
    let mut parts = line.split(';');
    let block = parts.next()?;
    let first_state = parts.next()?.parse().ok()?;
    let properties = parts
        .next()
        .unwrap_or_default()
        .split('|')
        .filter(|property| !property.is_empty())
        .map(|property| {
            let (name, values) = property.split_once('=')?;
            Some((name, values.split(',').collect()))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Line {
        block,
        first_state,
        properties,
    })
}

#[lifecycle(register)]
fn register() {
    ClientPlayNetworking::register_global_receiver(ids::CHANNEL_SYNC, |data| {
        let Ok(text) = std::str::from_utf8(data) else {
            return;
        };
        for line in text.lines() {
            if line.starts_with("item ") {
                match parse_item(line) {
                    Some((item, id)) => {
                        if let Err(error) = bind_item(item, id) {
                            warn(&format!("{item} not bound: {error:?}"));
                        }
                    }
                    None => warn(&format!("bad sync line {line:?}")),
                }
                continue;
            }
            let Some(line) = parse(line) else {
                warn(&format!("bad sync line {line:?}"));
                continue;
            };
            let layout: Vec<(&str, &[&str])> = line
                .properties
                .iter()
                .map(|(name, values)| (*name, values.as_slice()))
                .collect();
            if let Err(error) = bind_block(line.block, line.first_state, &layout) {
                warn(&format!("{} not bound: {error:?}", line.block));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{parse, parse_item};

    #[test]
    fn an_item_line_has_an_item_and_an_id() {
        assert_eq!(parse_item("item gems:ruby 1048576"), Some(("gems:ruby", 1_048_576)));
        assert_eq!(parse_item("item gems:ruby"), None);
        assert_eq!(parse_item("gems:ruby 5"), None);
    }

    #[test]
    fn a_line_has_a_block_a_first_state_and_properties() {
        let line = parse("pipes:pipe;40000;axis=x,y,z|lit=true,false").unwrap();
        assert_eq!(line.block, "pipes:pipe");
        assert_eq!(line.first_state, 40000);
        assert_eq!(line.properties[1], ("lit", vec!["true", "false"]));
        assert!(parse("pipes:pipe;nope").is_none());
        assert!(parse("pipes:pipe;1").unwrap().properties.is_empty());
    }
}
