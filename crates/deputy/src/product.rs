//! [`Deputy`], the roster of one business.
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Who works at one business, when they are due and when they worked, ie
/// `<Deputy account=$entity:cafe verbs=["staff"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Deputy>)]
pub struct Deputy {
	/// The [`DeputyAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `shifts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One business's part of the API, which is its contract.
#[derive(Clone)]
pub(crate) struct DeputyBusiness {
	pub api: ApiClient,
	/// Which business, as its account names it.
	pub install: SmolStr,
}

impl ProductTag for Deputy {
	const ID: &'static str = "deputy";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A token has none: it does whatever the person who made it may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<DeputyAccount>()?;
		let (base, install) = (account.base()?, account.install.clone());
		let business = DeputyBusiness {
			api: mount.api(base, Audience::Account, DeputyReader)?,
			install,
		};
		mount.contract(StaffClient::new(business.clone()))?;
		mount.feed(business.feed());
		mount.hook(DeputyHook { business });
		OK
	}
}

impl ProductProvider for DeputyBusiness {
	fn id(&self) -> &'static str { Deputy::ID }
	fn describe(&self) -> String { format!("deputy {}", self.install) }
}

impl DeputyBusiness {
	/// Ask for `request`, a read.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// The records of `table` that `search` finds, of the page `page` names.
	pub async fn search<T: DeserializeOwned>(
		&self,
		action: &'static str,
		table: &str,
		search: &WireSearch,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		let (body, start) = search.body(page)?;
		let request = Request::post(format!("v1/resource/{table}/QUERY"))
			.with_json_body(&body)?;
		let items = self.read::<Vec<T>>(action, request).await?;
		Paged {
			next: (items.len() >= WireSearch::PAGE)
				.then(|| PageCursor::new((start + items.len()).to_string())),
			items,
		}
		.xok()
	}

	/// Every record of a listing, over all of its pages.
	pub async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: impl Fn() -> Request,
	) -> Result<Vec<T>> {
		let mut records = Vec::new();
		let mut page = None;
		loop {
			let request = WirePage::<T>::request(request(), page.as_ref());
			let answer = self.read::<WirePage<T>>(action, request).await?;
			page = answer.next();
			records.extend(answer.data);
			if page.is_none() {
				return records.xok();
			}
		}
	}

	/// Shared with a feed, which answers as its product does.
	pub fn shared(&self) -> Arc<dyn ProductProvider> { Arc::new(self.clone()) }
}
