//! What a verb does to the world, and what a scene says of it.
use super::verb_guard::forbidden;
use crate::prelude::*;
use beet::prelude::*;

/// One thing a verb does. A verb has as many as are so: a mail sent is
/// `Write`, `Shared` and `Permanent`, and a transfer between two accounts of
/// one's own is `Write` and `Money` alone.
///
/// A label says what is so and decides nothing, which [`VerbRules`] does.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum VerbLabel {
	/// Answers what is there.
	Read,
	/// Changes something.
	Write,
	/// Somebody else sees it or is told of it.
	Shared,
	/// It cannot be taken back.
	Permanent,
	/// Moves money.
	Money,
}

/// Every [`VerbLabel`] of a verb, on its route.
#[derive(Debug, Default, Clone, PartialEq, Eq, Component, Reflect)]
#[reflect(Component, Default)]
pub struct VerbLabels(Vec<VerbLabel>);

impl VerbLabels {
	pub fn new(labels: impl IntoIterator<Item = VerbLabel>) -> Self {
		let mut this = Self::default();
		for label in labels {
			this.insert(label);
		}
		this
	}
	pub fn contains(&self, label: VerbLabel) -> bool { self.0.contains(&label) }
	pub fn iter(&self) -> impl '_ + Iterator<Item = VerbLabel> {
		self.0.iter().copied()
	}
	pub(super) fn insert(&mut self, label: VerbLabel) {
		if !self.contains(label) {
			self.0.push(label);
		}
	}
}

/// What becomes of an agent's call, the mildest first.
#[derive(
	Debug,
	Clone,
	Copy,
	PartialEq,
	Eq,
	PartialOrd,
	Ord,
	Hash,
	Default,
	Reflect,
	Serialize,
	Deserialize,
)]
#[reflect(Default)]
pub enum VerbRule {
	/// It runs.
	Allow,
	/// Somebody consents, and may do so for every later call of it.
	#[default]
	Ask,
	/// Somebody consents to each call apart.
	AskEachTime,
	/// It is refused, and a person runs it.
	Refuse,
}

/// What a scene lets be done with the verbs at or beneath this entity.
///
/// ```bsx
/// <Gmail account="work" verbs=["mail", "mail/send"]
/// 	{VerbRules{shared: Allow, permanent: Ask}}/>
/// ```
///
/// Declared on a product, a router over several or the scene's root. Each field
/// is decided by the nearest that gives it, one left out being the next one
/// up's to say, and at last the default beside it here.
///
/// A verb of several labels takes the strictest of theirs, and one named in
/// `verbs` takes that rule instead. Only an agent's calls are held to a rule: a
/// person's own passes.
#[derive(Debug, Default, Clone, PartialEq, Component, Reflect)]
#[reflect(Component, Default)]
pub struct VerbRules {
	/// [`VerbRule::Allow`] by default.
	pub read: Option<VerbRule>,
	/// [`VerbRule::Ask`] by default.
	pub write: Option<VerbRule>,
	/// [`VerbRule::Ask`] by default.
	pub shared: Option<VerbRule>,
	/// [`VerbRule::AskEachTime`] by default.
	pub permanent: Option<VerbRule>,
	/// [`VerbRule::AskEachTime`] by default.
	pub money: Option<VerbRule>,
	/// For a call whose vendor cannot tell a repeat of it, ie a refund where
	/// the product lacks [`PaymentAbility::Keyed`]. Applied beside the others
	/// and over a verb's own. [`VerbRule::Refuse`] by default.
	pub repeatable: Option<VerbRule>,
	/// By the verb's name, ie `mail/send`.
	pub verbs: HashMap<SmolStr, VerbRule>,
	/// The labels a request still carrying what a vendor sent is refused,
	/// whoever makes it, so a handler forwarding one does nothing of the kind.
	/// `Money` by default, and an empty list refuses none.
	pub refuse_arrivals: Option<Vec<VerbLabel>>,
}

impl VerbRules {
	/// The rule for `verb` in `stack`, the nearest first.
	pub(super) fn rule(
		stack: &[Self],
		verb: &Verb,
		is_repeatable: bool,
	) -> VerbRule {
		let named = stack
			.iter()
			.find_map(|rules| rules.verbs.get(verb.name()).copied());
		let rule = named.unwrap_or_else(|| {
			verb.labels()
				.iter()
				.map(|label| Self::of_label(stack, label))
				.max()
				.unwrap_or_default()
		});
		match is_repeatable {
			true => stack
				.iter()
				.find_map(|rules| rules.repeatable)
				.unwrap_or(VerbRule::Refuse)
				.max(rule),
			false => rule,
		}
	}

	/// Whether `verb` is refused a request carrying what a vendor sent.
	pub(super) fn refuses_arrival(stack: &[Self], verb: &Verb) -> bool {
		match stack
			.iter()
			.find_map(|rules| rules.refuse_arrivals.as_ref())
		{
			Some(labels) => {
				labels.iter().any(|label| verb.labels().contains(*label))
			}
			None => verb.labels().contains(VerbLabel::Money),
		}
	}

	fn of_label(stack: &[Self], label: VerbLabel) -> VerbRule {
		let (given, otherwise): (fn(&Self) -> Option<VerbRule>, _) = match label
		{
			VerbLabel::Read => (|rules| rules.read, VerbRule::Allow),
			VerbLabel::Write => (|rules| rules.write, VerbRule::Ask),
			VerbLabel::Shared => (|rules| rules.shared, VerbRule::Ask),
			VerbLabel::Permanent => {
				(|rules| rules.permanent, VerbRule::AskEachTime)
			}
			VerbLabel::Money => (|rules| rules.money, VerbRule::AskEachTime),
		};
		stack.iter().find_map(given).unwrap_or(otherwise)
	}
}

/// Middleware holding a call to the scene's [`VerbRules`].
#[action]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[component(on_add = MiddlewareList::<Request, Response>::on_add::<Self>)]
pub async fn ApplyVerbRules(
	cx: ActionContext<(Request, Next<Request, Response>)>,
) -> Result<Response> {
	let route = cx.caller.clone();
	let (mut request, next) = cx.input;
	let verb = route.get_cloned::<Verb>().await?;
	let stack = route
		.with_state::<AncestorQuery<&VerbRules>, _>(|entity, query| {
			query
				.get_all(entity)
				.into_iter()
				.cloned()
				.collect::<Vec<_>>()
		})
		.await?;
	// 1. what a vendor sent asks for nothing of the labels kept from it
	let is_arrival = request.extensions.get::<ChangeArrival>().is_some()
		|| request.extensions.get::<PostArrival>().is_some();
	if is_arrival && VerbRules::refuses_arrival(&stack, &verb) {
		return Err(forbidden(
			"what a vendor sent may not ask for this: build a request of your \
			 own, or say otherwise in `VerbRules::refuse_arrivals`",
		));
	}
	// 2. an agent is held to the rule
	if AgentCall::of(&request).is_some() {
		let is_repeatable = verb.is_repeatable(route.clone()).await?;
		let each_time = match VerbRules::rule(&stack, &verb, is_repeatable) {
			VerbRule::Allow => None,
			VerbRule::Ask => Some(false),
			VerbRule::AskEachTime => Some(true),
			VerbRule::Refuse => {
				return Err(forbidden(
					"here this is a person's alone: ask them to run it",
				));
			}
		};
		if let Some(each_time) = each_time {
			AskPermission {
				each_time,
				..default()
			}
			.ask(&route, &mut request)
			.await?;
		}
	}
	next.call(request).await
}

#[cfg(test)]
mod test {
	use super::*;

	/// Any component stands for a verb's action, none being called.
	#[derive(Default, Component)]
	struct Noop;

	fn send() -> Verb {
		Verb::shared::<Noop>("mail/send").and(VerbLabel::Permanent)
	}

	fn rule(stack: &[VerbRules], verb: Verb) -> VerbRule {
		VerbRules::rule(stack, &verb, false)
	}

	#[beet::test]
	fn defaults() {
		rule(&[], Verb::read::<Noop>("mail/list")).xpect_eq(VerbRule::Allow);
		rule(&[], Verb::write::<Noop>("mail/draft")).xpect_eq(VerbRule::Ask);
		rule(&[], send()).xpect_eq(VerbRule::AskEachTime);
		rule(&[], Verb::money::<Noop>("bank/transfer"))
			.xpect_eq(VerbRule::AskEachTime);
		VerbRules::rule(&[], &Verb::money::<Noop>("payments/refund"), true)
			.xpect_eq(VerbRule::Refuse);
	}

	/// Every label is the scene's to decide, money among them.
	#[beet::test]
	fn every_label_is_configured() {
		let rules = [VerbRules {
			read: Some(VerbRule::Refuse),
			write: Some(VerbRule::Allow),
			money: Some(VerbRule::Allow),
			repeatable: Some(VerbRule::Ask),
			..default()
		}];
		let transfer = || Verb::money::<Noop>("bank/transfer");
		rule(&rules, Verb::read::<Noop>("mail/list"))
			.xpect_eq(VerbRule::Refuse);
		rule(&rules, transfer()).xpect_eq(VerbRule::Allow);
		VerbRules::rule(&rules, &transfer(), true).xpect_eq(VerbRule::Ask);
		// the strictest of several, here one nobody configured
		rule(&rules, transfer().and(VerbLabel::Shared)).xpect_eq(VerbRule::Ask);
	}

	/// The nearest that says decides, a verb's name before its labels.
	#[beet::test]
	fn the_nearest_decides() {
		let product = VerbRules {
			permanent: Some(VerbRule::Ask),
			..default()
		};
		let scene = VerbRules {
			permanent: Some(VerbRule::Refuse),
			shared: Some(VerbRule::Allow),
			write: Some(VerbRule::Allow),
			..default()
		};
		rule(&[product.clone(), scene.clone()], send()).xpect_eq(VerbRule::Ask);
		let named = VerbRules {
			verbs: [("mail/send".into(), VerbRule::Allow)]
				.into_iter()
				.collect(),
			..scene
		};
		rule(&[product, named], send()).xpect_eq(VerbRule::Allow);
	}

	#[beet::test]
	fn arrivals_are_configured() {
		let refund = Verb::money::<Noop>("payments/refund");
		VerbRules::refuses_arrival(&[], &refund).xpect_true();
		VerbRules::refuses_arrival(&[], &send()).xpect_false();
		let rules = [VerbRules {
			refuse_arrivals: Some(vec![VerbLabel::Permanent]),
			..default()
		}];
		VerbRules::refuses_arrival(&rules, &refund).xpect_false();
		VerbRules::refuses_arrival(&rules, &send()).xpect_true();
	}

	#[beet::test]
	fn is_declared_in_markup() {
		let mut app = App::new();
		app.add_plugins((MinimalPlugins, AsyncPlugin, RouterPlugin))
			.register_type::<VerbRules>();
		let entity = BsxParser::spawn(
			app.world_mut(),
			r#"<div {VerbRules{shared: Allow, verbs: {"mail/send": Ask}, refuse_arrivals: []}}/>"#,
		)
		.unwrap();
		let rules = app.world().get::<VerbRules>(entity).unwrap();
		rules.shared.xpect_eq(Some(VerbRule::Allow));
		rules.money.xpect_none();
		rules
			.verbs
			.get("mail/send")
			.copied()
			.xpect_eq(Some(VerbRule::Ask));
		rules.refuse_arrivals.clone().xpect_eq(Some(vec![]));
	}
}
