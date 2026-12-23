//! [`VerbSet`], the names of a tag's `verbs` read against what it offers.
use crate::prelude::*;
use beet::prelude::*;

/// Which of the verbs offered a tag mounts.
///
/// Empty is every read. `mail` is that contract's reads, `mail/send` that verb.
#[derive(Debug, Default, Clone)]
pub(super) struct VerbSet(Vec<SmolStr>);

/// A verb a product offers.
#[derive(Debug, Clone)]
pub(super) struct OfferedVerb {
	/// The name mounting its reads together, a contract's prefix or the
	/// product's id.
	pub group: &'static str,
	pub verb: Verb,
	/// Whether the product has what it needs.
	pub able: bool,
	/// Whether it is the product's own, of no contract.
	pub own: bool,
}

impl VerbSet {
	pub fn new(names: &[SmolStr]) -> Self { Self(names.to_vec()) }

	/// Those of `offered` this names.
	///
	/// # Errors
	/// Errors where a name is nothing offered, listing what is.
	pub fn select(&self, offered: Vec<OfferedVerb>) -> Result<Vec<Verb>> {
		if let Some(unknown) = self.0.iter().find(|name| {
			!offered.iter().any(|offer| {
				offer.group == name.as_str()
					|| offer.verb.name() == name.as_str()
			})
		}) {
			let mut names = offered
				.iter()
				.flat_map(|offer| [offer.group, offer.verb.name()])
				.map(|name| format!("`{name}`"))
				.collect::<Vec<_>>();
			names.sort();
			names.dedup();
			bevybail!(
				"no verb here is `{unknown}`, which are {}",
				names.join(", ")
			);
		}
		offered
			.into_iter()
			.filter(|offer| self.takes(offer))
			.map(|offer| offer.verb)
			.collect::<Vec<_>>()
			.xok()
	}

	fn takes(&self, offer: &OfferedVerb) -> bool {
		let spelled = |name: &str| self.0.iter().any(|named| named == name);
		if spelled(offer.verb.name()) {
			return true;
		}
		let together = match self.0.is_empty() {
			true => !offer.own,
			false => spelled(offer.group),
		};
		together && offer.able && offer.verb.labels().contains(VerbLabel::Read)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Any component stands for a verb's action, none being called.
	#[derive(Default, Component)]
	struct Noop;

	fn offered() -> Vec<OfferedVerb> {
		let offer = |group, verb, able| OfferedVerb {
			group,
			verb,
			able,
			own: group == "gmail",
		};
		vec![
			offer("mail", Verb::read::<Noop>("mail/list"), true),
			offer("mail", Verb::read::<Noop>("mail/thread/:thread"), false),
			offer("mail", Verb::shared::<Noop>("mail/send"), true),
			offer("contacts", Verb::read::<Noop>("contacts/list"), true),
			offer("gmail", Verb::read::<Noop>("gmail/filters"), true),
		]
	}

	fn select(names: &[&str]) -> Result<Vec<&'static str>> {
		let names = names.iter().copied().map(SmolStr::new).collect::<Vec<_>>();
		VerbSet::new(&names)
			.select(offered())?
			.iter()
			.map(Verb::name)
			.collect::<Vec<_>>()
			.xok()
	}

	#[beet::test]
	fn acts_only_by_name() {
		// nothing said is every read that can work, and none of its own
		select(&[])
			.unwrap()
			.xpect_eq(vec!["mail/list", "contacts/list"]);
		select(&["mail"]).unwrap().xpect_eq(vec!["mail/list"]);
		select(&["mail/send"]).unwrap().xpect_eq(vec!["mail/send"]);
		select(&["gmail"]).unwrap().xpect_eq(vec!["gmail/filters"]);
		// one that cannot work is mounted where it is spelled out
		select(&["mail/thread"])
			.unwrap()
			.xpect_eq(vec!["mail/thread"]);
	}

	#[beet::test]
	fn an_unknown_name_lists_the_offered() {
		select(&["mail/sned"])
			.unwrap_err()
			.to_string()
			.xpect_contains("`mail/sned`")
			.xpect_contains("`mail/send`")
			.xpect_contains("`contacts`");
	}
}
