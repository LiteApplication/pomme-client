use std::rc::Rc;

use pomme_item::{ItemStack, ItemStackData};
use pomme_protocol::item as wire;
use pomme_registry::builtin::ItemKind;

use super::types::{ParticleType, TypedParticleOptions};

/// Vanilla `ItemParticleOption`, which holds an `ItemStackTemplate`: an item
/// with a count and a component patch.
pub(crate) struct ItemParticleOption {
    particle_type: Rc<ParticleType<Self>>,
    item: ItemStackData,
}

impl ItemParticleOption {
    pub(crate) fn new(particle_type: Rc<ParticleType<Self>>, item: ItemKind) -> Self {
        Self::from_stack(particle_type, ItemStackData::new(item, 1))
    }

    pub(crate) fn from_stack(particle_type: Rc<ParticleType<Self>>, item: ItemStackData) -> Self {
        Self {
            particle_type,
            item,
        }
    }

    /// `ItemParticleOption.streamCodec`, from the template
    /// (`ItemCodec::read_template`) a packet carried; `None` for an item this
    /// version lacks.
    pub(crate) fn from_wire(
        particle_type: Rc<ParticleType<Self>>,
        template: &wire::ItemStack,
    ) -> Option<Self> {
        let item = ItemStack::from_wire(template).as_present().cloned()?;
        Some(Self::from_stack(particle_type, item))
    }

    pub(crate) fn get_item(&self) -> &ItemStackData {
        &self.item
    }
}

impl TypedParticleOptions for ItemParticleOption {
    fn particle_type(&self) -> &ParticleType<Self> {
        &self.particle_type
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::resource_id;

    fn particle_type() -> Rc<ParticleType<ItemParticleOption>> {
        Rc::new(ParticleType::new(resource_id!("minecraft:item"), false))
    }

    #[test]
    fn option_keeps_its_type_and_item() {
        let option = ItemParticleOption::new(particle_type(), ItemKind::Snowball);
        assert_eq!(option.get_item().kind, ItemKind::Snowball);
        assert_eq!(option.get_item().count, 1);
        assert_eq!(
            option.particle_type().info().name(),
            &resource_id!("minecraft:item")
        );
    }

    #[test]
    fn option_built_from_a_wire_template_keeps_count_and_patch() {
        let stack = ItemStackData::new(ItemKind::Stick, 3);
        let option =
            ItemParticleOption::from_wire(particle_type(), &stack.to_wire()).expect("known item");
        assert_eq!(option.get_item(), &stack);
    }
}
