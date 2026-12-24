//! When a product lands: once the account it names has.
use crate::prelude::*;
use beet::prelude::*;

/// How a product's tag lands, kept beside it so its account can land it again,
/// ie where the account came second or was declared anew.
#[derive(Clone, Component)]
pub(crate) struct ProductLanding {
	land: fn(&mut World, Entity) -> Result,
	/// The routes, feeds and hooks landed beneath the tag.
	landed: Vec<Entity>,
}

impl ProductLanding {
	/// Record how `T` lands on `product`, and land it where what it names is
	/// ready.
	pub fn declare<T: ProductTag>(
		world: &mut World,
		product: Entity,
	) -> Result {
		// gone again before the hook's command ran
		let Some(source) = world
			.get_entity(product)
			.ok()
			.and_then(|entity| entity.get::<T>())
			.map(ProductTag::source)
		else {
			return OK;
		};
		let landed = world
			.entity_mut(product)
			.take::<Self>()
			.map(|landing| landing.landed)
			.unwrap_or_default();
		world.entity_mut(product).insert(Self {
			land: ProductMount::land::<T>,
			landed,
		});
		match source {
			ProductSource::Account(account) => {
				if world.get_entity(account).is_err() {
					bevybail!(
						"`{}` signs in with {account}, which is no entity: \
						 name its account's tag, ie `account=$entity:office`",
						T::ID
					);
				}
				world.entity_mut(product).insert(UsesVendorAccount(account));
				match world.entity(account).contains::<VendorAccount>() {
					true => Self::land(world, product),
					// the account lands its products as it does
					false => OK,
				}
			}
			ProductSource::Browser(_) | ProductSource::Address => {
				Self::land(world, product)
			}
		}
	}

	/// Land every product of `account`, which has just landed itself.
	pub fn land_products(world: &mut World, account: Entity) {
		let products = world
			.entity(account)
			.get::<VendorAccountProducts>()
			.map(|products| products.iter().collect::<Vec<_>>())
			.unwrap_or_default();
		for product in products {
			// one that will not land stops no other
			if let Err(err) = Self::land(world, product) {
				world.handle_command_error::<Self>(err);
			}
		}
	}

	/// Land `product`, what an earlier landing left beneath it gone first.
	fn land(world: &mut World, product: Entity) -> Result {
		let Some(mut landing) = world.get_mut::<Self>(product) else {
			return OK;
		};
		let land = landing.land;
		for landed in core::mem::take(&mut landing.landed) {
			world.despawn(landed);
		}
		let before = Self::children(world, product);
		let result = land(world, product);
		let landed = Self::children(world, product)
			.into_iter()
			.filter(|child| !before.contains(child))
			.collect::<Vec<_>>();
		match &result {
			Ok(()) => {
				if let Some(mut landing) = world.get_mut::<Self>(product) {
					landing.landed = landed;
				}
			}
			// all of it or none
			Err(_) => {
				for landed in landed {
					world.despawn(landed);
				}
			}
		}
		result
	}

	fn children(world: &World, product: Entity) -> Vec<Entity> {
		world
			.get::<Children>(product)
			.map(|children| children.iter().collect())
			.unwrap_or_default()
	}
}
