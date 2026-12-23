//! [`EmploymentHeroPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Employment Hero's tags.
#[derive(Debug, Default, Clone)]
pub struct EmploymentHeroPlugin;

impl Plugin for EmploymentHeroPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<EmploymentHeroAccount>()
			.register_type::<WorkplaceZone>()
			.register_type::<EmploymentHero>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Load `markup` as an entry does, under this crate's plugin,
	/// failing on any tag or spread nothing registers.
	fn load(markup: &str) -> App {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, EmploymentHeroPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
		app
	}

	/// The zone of a workplace is read as it is written.
	#[beet::test]
	fn roster_loads() {
		let mut app = load(include_str!("../examples/roster.bsx"));
		app.world_mut()
			.query_once::<&EmploymentHero>()
			.first()
			.unwrap()
			.zones
			.clone()
			.xpect_eq(vec![WorkplaceZone {
				workplace: "Harbor".into(),
				zone: "Australia/Perth".into(),
			}]);
	}

	#[beet::test]
	fn time_clock_loads() {
		let _app = load(include_str!("../examples/time_clock.bsx"));
	}
}
