//! [`Contract`], and the [`Verb`]s its handle offers as routes.
use crate::prelude::*;
use beet::prelude::*;

/// A capability several products share: the handle a product lands.
pub trait Contract: Component + Clone {
	/// The first segment of its routes, ie `mail`.
	const PREFIX: &'static str;
	fn verbs() -> Vec<Verb>;
	fn provider(&self) -> &dyn ProductProvider;
	/// Called by [`ProductMount::contract`].
	fn with_receipts(self, receipts: CallReceipts) -> Self;
	/// Whether the product has what `verb` needs. One that has not is mounted
	/// only where a scene spells it out, answering [`Unsupported`].
	fn offers(&self, verb: &Verb) -> bool {
		let _ = verb;
		true
	}
	/// The nearest at or above `caller`, or an error naming what declares one.
	fn of(caller: &AsyncEntity) -> Reply<Self> {
		let caller = caller.clone();
		Box::pin(async move {
			caller
				.with_state::<AncestorQuery<&Self>, _>(|entity, query| {
					query.get(entity).cloned()
				})
				.await?
				.map_err(|_| {
					bevyhow!(
						"nothing here answers `{}`: declare a product that \
						 offers it, ie a tag from the adapter's README, at or \
						 above this entity",
						Self::PREFIX
					)
				})
		})
	}
}

/// One route of a contract or a product.
///
/// Kept on its route, where [`ApplyVerbRules`] reads it.
#[derive(Clone, Component)]
pub struct Verb {
	path: &'static str,
	labels: VerbLabels,
	shows: Option<PermissionDetails>,
	repeatable: Option<fn(AsyncEntity) -> Reply<bool>>,
	spawn: fn(&mut EntityCommands),
}

impl Verb {
	/// `T` is an `#[action(route)]` component, answering a request.
	pub fn new<T: Component + Default>(
		path: &'static str,
		labels: impl IntoIterator<Item = VerbLabel>,
	) -> Self {
		Self {
			path,
			labels: VerbLabels::new(labels),
			shows: None,
			repeatable: None,
			spawn: |entity| {
				entity.insert(T::default());
			},
		}
	}
	/// [`VerbLabel::Read`] alone.
	pub fn read<T: Component + Default>(path: &'static str) -> Self {
		Self::new::<T>(path, [VerbLabel::Read])
	}
	/// [`VerbLabel::Write`] alone.
	pub fn write<T: Component + Default>(path: &'static str) -> Self {
		Self::new::<T>(path, [VerbLabel::Write])
	}
	/// [`VerbLabel::Write`] and [`VerbLabel::Shared`].
	pub fn shared<T: Component + Default>(path: &'static str) -> Self {
		Self::new::<T>(path, [VerbLabel::Write, VerbLabel::Shared])
	}
	/// [`VerbLabel::Write`] and [`VerbLabel::Money`].
	pub fn money<T: Component + Default>(path: &'static str) -> Self {
		Self::new::<T>(path, [VerbLabel::Write, VerbLabel::Money])
	}
	/// This label too.
	pub fn and(mut self, label: VerbLabel) -> Self {
		self.labels.insert(label);
		self
	}
	/// What an agent's call would act on, in one line shown to whoever is
	/// asked to consent, ie the contact, number and total of an invoice.
	///
	/// `line` is the route's [`PermissionDetails`]: the route's entity its
	/// caller, from which the handle resolves, and its input a copy of the
	/// request. Its error is the call's and nobody is asked, so it fails only
	/// where the call would, ie an invoice that is not there, and names by its
	/// id what the product cannot read back.
	pub fn shows<M>(
		mut self,
		line: impl IntoAction<M, In = Request, Out = String>,
	) -> Self {
		self.shows = Some(PermissionDetails::new(line));
		self
	}
	/// Held to [`VerbRules::repeatable`] too where `rule` holds, asked of the
	/// route's entity at each call, ie a refund whose vendor cannot tell a
	/// repeat. A `rule` that fails refuses the call.
	pub fn repeatable_where(
		mut self,
		rule: fn(AsyncEntity) -> Reply<bool>,
	) -> Self {
		self.repeatable = Some(rule);
		self
	}
	/// Its whole path, its captures among it, ie `tasks/set-status/:board/:task`.
	pub fn path(&self) -> &'static str { self.path }
	/// What a scene names it by, its path without the captures, ie
	/// `tasks/set-status`.
	pub fn name(&self) -> &'static str {
		let captures = [self.path.find("/:"), self.path.find("/*")];
		match captures.into_iter().flatten().min() {
			Some(index) => &self.path[..index],
			None => self.path,
		}
	}
	/// Whether `name` is its [`name`](Self::name) or its whole path.
	pub(crate) fn is_named(&self, name: &str) -> bool {
		name == self.path || name == self.name()
	}
	/// Whether its first segment is `prefix`.
	pub(crate) fn is_under(&self, prefix: &str) -> bool {
		self.path.split('/').next() == Some(prefix)
	}
	pub fn labels(&self) -> &VerbLabels { &self.labels }
	/// Insert its action.
	pub(crate) fn insert_action(&self, entity: &mut EntityCommands) {
		(self.spawn)(entity)
	}
	/// What [`shows`](Self::shows) was given.
	pub(crate) fn details(&self) -> Option<&PermissionDetails> {
		self.shows.as_ref()
	}
	/// The text a call gives `name`, in its path or its params, for a line it
	/// [`shows`](Self::shows).
	///
	/// # Errors
	/// Errors where it gives none.
	pub(crate) fn argument(request: &Request, name: &str) -> Result<SmolStr> {
		Self::find_argument(request, name)?
			.ok_or_else(|| bevyhow!("the call names no `{name}`"))
	}
	/// [`argument`](Self::argument), `None` where it gives none.
	pub(crate) fn find_argument(
		request: &Request,
		name: &str,
	) -> Result<Option<SmolStr>> {
		if let Some(captured) = request.captures().joined(name) {
			return SmolStr::from(captured).xsome().xok();
		}
		match request.params().last(name) {
			Some(ParamInput::Text(text)) => text.clone().xsome().xok(),
			// as an agent's every argument is
			Some(ParamInput::Json(json)) => {
				MediaType::Json.deserialize(json.as_bytes())
			}
			Some(ParamInput::Bare | ParamInput::Remove) | None => None.xok(),
		}
	}
	/// Whether [`repeatable_where`](Self::repeatable_where) holds.
	pub(crate) async fn is_repeatable(
		&self,
		route: AsyncEntity,
	) -> Result<bool> {
		match self.repeatable {
			Some(rule) => rule(route).await,
			None => false.xok(),
		}
	}
}

impl core::fmt::Debug for Verb {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.debug_struct("Verb")
			.field("path", &self.path)
			.field("labels", &self.labels)
			.finish_non_exhaustive()
	}
}
