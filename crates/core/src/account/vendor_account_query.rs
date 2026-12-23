//! Which products sign in with which account, and what they need of it.
use crate::prelude::*;
use beet::prelude::*;

/// The account a product signs in with, its target listing the products.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deref, Component, Reflect)]
#[reflect(Component)]
#[relationship(relationship_target = VendorAccountProducts)]
pub struct UsesVendorAccount(#[entities] pub Entity);

/// The products signing in with an account.
///
/// Never `linked_spawn`: a product lives in its own part of the scene.
#[derive(Debug, Deref, Component, Reflect)]
#[reflect(Component)]
#[relationship_target(relationship = UsesVendorAccount)]
pub struct VendorAccountProducts(Vec<Entity>);

/// What a product's mounted verbs and watched resources need of the grant.
#[derive(Debug, Default, Clone, Deref, Component)]
pub struct ProductScopes(pub Vec<ScopeNeed>);

/// Accounts by name, and the scopes their products need together.
#[derive(SystemParam)]
pub struct VendorAccountQuery<'w, 's> {
	accounts: Query<'w, 's, (Entity, &'static VendorAccount)>,
	products: Query<'w, 's, &'static VendorAccountProducts>,
	uses: AncestorQuery<'w, 's, &'static UsesVendorAccount>,
	scopes: Query<'w, 's, &'static ProductScopes>,
}

impl VendorAccountQuery<'_, '_> {
	/// Every declared account.
	pub fn iter(&self) -> impl Iterator<Item = (Entity, &VendorAccount)> {
		self.accounts.iter()
	}

	/// The one account of this name.
	///
	/// # Errors
	/// Errors where none or several have it, listing those declared.
	pub fn by_name(&self, name: &str) -> Result<(Entity, &VendorAccount)> {
		let mut named = self
			.accounts
			.iter()
			.filter(|(_, account)| account.name() == name);
		match (named.next(), named.next()) {
			(Some(found), None) => found.xok(),
			(Some(_), Some(_)) => bevybail!(
				"several accounts are named `{name}`: a name must pick out one"
			),
			(None, _) => {
				let mut names = self
					.accounts
					.iter()
					.map(|(_, account)| format!("`{}`", account.name()))
					.collect::<Vec<_>>();
				names.sort();
				bevybail!(
					"no account is named `{name}`, the declared are: {}",
					names.join(", ")
				)
			}
		}
	}

	/// The account of `product`, or of the product `product` is beneath.
	pub fn of(&self, product: Entity) -> Result<&VendorAccount> {
		let account = self.uses.get(product)?.0;
		self.accounts
			.get(account)
			.map(|(_, account)| account)
			.map_err(|_| {
				bevyhow!("the account {account} of {product} has not landed")
			})
	}

	/// The union over every verb its products mount and resource they watch, a
	/// need another's scope already meets adding nothing.
	pub fn scopes(&self, account: Entity) -> ScopeSet {
		let needs = self
			.products
			.get(account)
			.into_iter()
			.flat_map(|products| products.iter())
			.filter_map(|product| self.scopes.get(product).ok())
			.flat_map(|scopes| scopes.iter());
		ScopeNeed::union(needs)
	}
}

impl ScopeNeed {
	/// Whether `granted` holds one of the sets that suffice.
	pub fn is_met(&self, granted: &ScopeSet) -> bool {
		self.any_of.is_empty()
			|| self.any_of.iter().any(|set| granted.covers(set))
	}

	/// The fewest scopes meeting every one of `needs`: those with no choice
	/// first, then the narrowest of each still unmet.
	pub fn union<'a>(needs: impl IntoIterator<Item = &'a Self>) -> ScopeSet {
		let mut needs = needs.into_iter().collect::<Vec<_>>();
		needs.sort_by_key(|need| need.any_of.len());
		let mut union = ScopeSet::default();
		for need in needs {
			if !need.is_met(&union)
				&& let Some(narrowest) = need.any_of.first()
			{
				union = union.union(narrowest);
			}
		}
		union
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn scopes(scopes: &[&str]) -> ScopeSet {
		scopes.iter().copied().map(SmolStr::new).collect()
	}

	fn need(any_of: &[&[&str]]) -> ScopeNeed {
		ScopeNeed {
			used_by: "mail/list",
			any_of: any_of.iter().map(|set| scopes(set)).collect(),
		}
	}

	/// A wider scope another verb needs anyway covers the narrow one, whichever
	/// is asked first.
	#[beet::test]
	fn asks_for_no_more_than_is_used() {
		let list = need(&[&["readonly"], &["modify"]]);
		let archive = need(&[&["modify"]]);
		ScopeNeed::union([&list, &archive]).xpect_eq(scopes(&["modify"]));
		ScopeNeed::union([&archive, &list]).xpect_eq(scopes(&["modify"]));
		ScopeNeed::union([&list]).xpect_eq(scopes(&["readonly"]));
		// a key's vendor has no scopes
		need(&[]).is_met(&default()).xpect_true();
	}

	#[beet::test]
	fn unites_what_every_product_uses() {
		let mut world = CorePlugin::world();
		let account = world.spawn_empty().id();
		for need in [need(&[&["mail"]]), need(&[&["calendar"]])] {
			world
				.spawn((UsesVendorAccount(account), ProductScopes(vec![need])));
		}
		world
			.with_state::<VendorAccountQuery, _>(|query| query.scopes(account))
			.xpect_eq(scopes(&["mail", "calendar"]));
	}

	#[beet::test]
	fn an_unknown_name_lists_the_declared() {
		CorePlugin::world()
			.with_state::<VendorAccountQuery, _>(|query| {
				query.by_name("office").map(|(entity, _)| entity)
			})
			.unwrap_err()
			.to_string()
			.xpect_contains("no account is named `office`");
	}
}
