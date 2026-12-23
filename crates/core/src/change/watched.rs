//! [`Watched`], what a scene watches.
use crate::prelude::*;
use beet::prelude::*;

/// The feeds, hooks and sockets beneath an entity, as its products landed
/// them.
#[derive(Clone, Default)]
pub(super) struct Watched {
	pub feeds: Vec<WatchedFeed>,
	pub hooks: Vec<(Entity, ProductHook)>,
	pub sockets: Vec<(Entity, ProductSocket)>,
	/// The routes taking what is posted into a thread.
	pub threads: Vec<Entity>,
}

/// A feed, and the nearest router above its product.
#[derive(Clone)]
pub(super) struct WatchedFeed {
	pub entity: Entity,
	pub feed: ChangeFeed,
	pub router: AsyncEntity,
}

impl Watched {
	/// Everything watched beneath `root`.
	pub async fn beneath(root: &AsyncEntity) -> Result<Self> {
		type Params<'w, 's> = (
			Query<'w, 's, (Entity, &'static ChangeFeed)>,
			Query<'w, 's, (Entity, &'static ProductHook)>,
			Query<'w, 's, (Entity, &'static ProductSocket)>,
			Query<'w, 's, Entity, With<VendorThreadRoute>>,
			Query<'w, 's, &'static ChildOf>,
			AncestorQuery<'w, 's, Entity, With<Router>>,
		);
		let world = root.world().clone();
		root.with_state::<Params, _>(
			move |root, (feeds, hooks, sockets, threads, parents, routers)| {
				let is_beneath = |entity: Entity| {
					parents.iter_ancestors(entity).any(|above| above == root)
				};
				let mut watched = Self {
					hooks: hooks
						.iter()
						.filter(|(entity, _)| is_beneath(*entity))
						.map(|(entity, hook)| (entity, hook.clone()))
						.collect(),
					sockets: sockets
						.iter()
						.filter(|(entity, _)| is_beneath(*entity))
						.map(|(entity, socket)| (entity, socket.clone()))
						.collect(),
					threads: threads
						.iter()
						.filter(|entity| is_beneath(*entity))
						.collect(),
					..default()
				};
				for (entity, feed) in feeds.iter() {
					if !is_beneath(entity) {
						continue;
					}
					let router = routers.get(entity).map_err(|_| {
						bevyhow!(
							"nothing would be told of what {feed:?} lands: \
							 declare its product beneath a `<Router/>`"
						)
					})?;
					watched.feeds.push(WatchedFeed {
						entity,
						feed: feed.clone(),
						router: world.entity(router),
					});
				}
				watched.xok()
			},
		)
		.await?
	}

	/// The feeds of the product `tag`.
	pub async fn beneath_product(tag: &AsyncEntity) -> Result<Vec<ChangeFeed>> {
		tag.with_state::<Query<(&ChangeFeed, &ChildOf)>, _>(|tag, feeds| {
			feeds
				.iter()
				.filter(|(_, child_of)| child_of.parent() == tag)
				.map(|(feed, _)| feed.clone())
				.collect::<Vec<_>>()
		})
		.await
	}

	/// Everything watched beneath the router `route` is one of.
	pub async fn beside(route: &AsyncEntity) -> Result<Self> {
		let router = route
			.with_state::<AncestorQuery<Entity, With<Router>>, _>(
				|entity, routers| routers.get(entity),
			)
			.await?
			.map_err(|_| bevyhow!("this route is beneath no `<Router/>`"))?;
		Self::beneath(&route.world().entity(router)).await
	}
}
