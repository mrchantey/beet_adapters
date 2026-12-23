//! A verb as a route of its product, guarded.
use crate::prelude::*;
use beet::prelude::*;

impl Verb {
	/// Spawn this as a route beneath `tag`, behind what every verb stands
	/// behind: strangers from the network refused, a call the account's grant
	/// does not cover, and what the scene's [`VerbRules`] say.
	///
	/// # Errors
	/// Errors where its action cannot answer a request.
	pub(crate) fn mount(&self, world: &mut World, tag: Entity) -> Result {
		let route = world
			.spawn((
				ChildOf(tag),
				PathPartial::new(self.path()),
				self.labels().clone(),
				self.clone(),
			))
			.id();
		let mut commands = world.commands();
		let mut entity = commands.entity(route);
		self.insert_action(&mut entity);
		// the last inserted stands outermost, so nobody is asked to consent to
		// what would be refused anyway
		if let Some(details) = self.details() {
			entity.insert(details.clone());
		}
		entity.insert((ApplyVerbRules, RequireScopes));
		entity.insert(RefuseStrangers);
		world.flush();

		let route = world.entity(route);
		if !route.contains::<Action<Request, Response>>()
			&& !route.contains::<ExchangeOverload>()
		{
			bevybail!(
				"the verb `{}` answers no request: write its action as \
				 `#[action(route)]`",
				self.name()
			);
		}
		OK
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Answers that it ran.
	#[action(route)]
	#[derive(Debug, Default, Clone, Component, Reflect)]
	#[reflect(Component, Default)]
	async fn Ran(_cx: ActionContext<RequestParts>) -> Result<MediaBytes> {
		MediaBytes::new_text("ran").xok()
	}

	/// No route, so it answers no request.
	#[action]
	#[derive(Debug, Default, Clone, Component, Reflect)]
	#[reflect(Component, Default)]
	async fn Bare(_cx: ActionContext<RequestParts>) -> Result<MediaBytes> {
		MediaBytes::new_text("ran").xok()
	}

	/// The status `verb` answers `request`.
	async fn ask(verb: Verb, request: Request) -> StatusCode {
		let mut world = (AsyncPlugin, RouterPlugin).into_world();
		let router = world.spawn(Router::with_defaults()).id();
		let tag = world.spawn(ChildOf(router)).id();
		verb.mount(&mut world, tag).unwrap();
		world.entity_mut(router).exchange(request).await.status()
	}

	fn from_agent() -> Request {
		let post = AgentPost::new_function_call(
			ActorId::AGENT,
			ThreadId::now(),
			"tasks/list",
			"call-1",
			"{}",
			PostStatus::Completed,
		);
		let Some(AgentPost::FunctionCall(call)) = post.as_agent_post() else {
			panic!("a call was posted");
		};
		AgentCall::new(Entity::PLACEHOLDER, call.into_owned())
			.stamp(Request::get("tasks/list"))
	}

	fn from_network() -> Request {
		Arrival::now().stamp(Request::get("tasks/list"))
	}

	#[beet::test]
	async fn refuses_a_stranger() {
		let verb = || Verb::read::<Ran>("tasks/list");
		ask(verb(), Request::get("tasks/list"))
			.await
			.xpect_eq(StatusCode::OK);
		ask(verb(), from_network())
			.await
			.xpect_eq(StatusCode::FORBIDDEN);
		// unless a middleware said who they are
		ask(verb(), Requester::new("ann").stamp(from_network()))
			.await
			.xpect_eq(StatusCode::OK);
	}

	#[beet::test]
	async fn money_moves_on_no_vendors_word() {
		let arrival = || {
			let mut request = Request::get("tasks/list");
			request.extensions.insert(ChangeArrival {
				feed: "stripe/shop/payments".into(),
				tag: Entity::PLACEHOLDER,
				change: Change::changed("payments", "p1", 1),
			});
			request
		};
		ask(Verb::money::<Ran>("tasks/list"), arrival())
			.await
			.xpect_eq(StatusCode::FORBIDDEN);
		ask(Verb::read::<Ran>("tasks/list"), arrival())
			.await
			.xpect_eq(StatusCode::OK);
	}

	/// A refund whose vendor cannot tell a repeat is no agent's.
	#[beet::test]
	async fn a_repeatable_call_is_refused() {
		let verb =
			|rule| Verb::read::<Ran>("tasks/list").repeatable_where(rule);
		ask(verb(|_| Box::pin(async { true.xok() })), from_agent())
			.await
			.xpect_eq(StatusCode::FORBIDDEN);
		ask(verb(|_| Box::pin(async { false.xok() })), from_agent())
			.await
			.xpect_eq(StatusCode::OK);
		// the person's own
		ask(
			verb(|_| Box::pin(async { true.xok() })),
			Request::get("tasks/list"),
		)
		.await
		.xpect_eq(StatusCode::OK);
		// a rule that cannot be asked lets nobody through
		ask(
			verb(|_| Box::pin(async { bevybail!("no handle") })),
			from_agent(),
		)
		.await
		.is_success()
		.xpect_false();
	}

	/// The line a permission would show, of the call's own arguments whichever
	/// way they came.
	#[beet::test]
	async fn shows_what_a_call_acts_on() {
		async fn named(cx: ActionContext<Request>) -> Result<String> {
			let task = Verb::argument(&cx.input, "task")?;
			let board = Verb::find_argument(&cx.input, "board")?;
			format!("the task {task} of {board:?}").xok()
		}
		let mut world = (AsyncPlugin, RouterPlugin).into_world();
		let tag = world.spawn_empty().id();
		Verb::shared::<Ran>("tasks/set-done/:task")
			.shows(named)
			.mount(&mut world, tag)
			.unwrap();
		world
			.query_filtered::<(), With<PermissionDetails>>()
			.single(&world)
			.unwrap();

		let params = RequestParams::new()
			.with("task", ParamInput::Json(r#""sweep""#.into()))
			.with("board", ParamInput::Text("home".into()));
		let request = Request::get(format!("tasks?{}", params.to_query()));
		Verb::argument(&request, "task")
			.unwrap()
			.as_str()
			.xpect_eq("sweep");
		Verb::find_argument(&request, "board")
			.unwrap()
			.unwrap()
			.as_str()
			.xpect_eq("home");
		Verb::find_argument(&request, "due").unwrap().xpect_none();
		Verb::argument(&request, "due").xpect_err();
	}

	/// A person's own call of an act passes unasked, and its route says what
	/// it does.
	#[beet::test]
	async fn an_act_is_asked_about() {
		let mut world = (AsyncPlugin, RouterPlugin).into_world();
		let router = world.spawn(Router::with_defaults()).id();
		let tag = world.spawn(ChildOf(router)).id();
		Verb::shared::<Ran>("tasks/create")
			.mount(&mut world, tag)
			.unwrap();
		world
			.entity_mut(router)
			.exchange(Request::get("tasks/create"))
			.await
			.status()
			.xpect_eq(StatusCode::OK);
		world
			.query::<&VerbLabels>()
			.single(&world)
			.unwrap()
			.iter()
			.collect::<Vec<_>>()
			.xpect_eq(vec![VerbLabel::Write, VerbLabel::Shared]);
	}

	#[beet::test]
	fn an_action_that_is_no_route_is_an_error() {
		let mut world = (AsyncPlugin, RouterPlugin).into_world();
		let tag = world.spawn_empty().id();
		Verb::read::<Bare>("tasks/list")
			.mount(&mut world, tag)
			.unwrap_err()
			.to_string()
			.xpect_contains("#[action(route)]");
	}

	#[beet::test]
	fn a_name_has_no_captures() {
		Verb::read::<Ran>("tasks/get/:task")
			.name()
			.xpect_eq("tasks/get");
		Verb::read::<Ran>("files/read/*path")
			.name()
			.xpect_eq("files/read");
		Verb::read::<Ran>("tasks/list")
			.name()
			.xpect_eq("tasks/list");
	}
}
