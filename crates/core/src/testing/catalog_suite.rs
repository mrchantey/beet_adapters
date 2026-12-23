//! The suite of [`Catalog`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;

/// What a mock holds for the suite of [`Catalog`].
#[derive(Debug, Clone)]
pub struct CatalogMockIds {
	/// Every product the vendor lists, over at least three pages, each last
	/// changed two days or more ago.
	pub products: Vec<CatalogProductId>,
	/// One of `products` on offer, of a single variant.
	pub product: CatalogProductId,
	/// What that variant costs.
	pub price: Money,
	/// One of `products` with several variants, and how many.
	pub varied: (CatalogProductId, usize),
	/// One no longer offered, whether or not it is listed, `None` where the
	/// product withdraws none.
	pub withdrawn: Option<CatalogProductId>,
}

impl ContractSuite for Catalog {
	type MockIds = CatalogMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = CatalogSuite {
				checks: ContractChecks::new(&mock),
				mock,
				handle,
				ids,
			};
			suite.listings().await?;
			suite.products().await?;
			suite.reads().await?;
			suite.changed().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct CatalogSuite {
	checks: ContractChecks,
	mock: MockTransport,
	handle: Catalog,
	ids: CatalogMockIds,
}

impl CatalogSuite {
	/// Every product is listed once, as it reads alone.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let all = checks.pages("list", |page| handle.list(None, page)).await?;
		let is_whole = all.len() == ids.products.len()
			&& ids
				.products
				.iter()
				.all(|product| all.iter().any(|listed| listed.id == *product));
		if !is_whole {
			bevybail!(
				"`list` listed {} of the {} products its mock holds, or others",
				all.len(),
				ids.products.len()
			);
		}
		self.expect(
			"list",
			"product a variant, itself where it has none",
			all.iter().all(|product| !product.variants.is_empty()),
		)?;
		for product in [&ids.product, &ids.varied.0] {
			let listed = all.iter().find(|listed| listed.id == *product);
			let read = self.read(product).await?;
			self.expect(
				"list",
				"product as it reads alone",
				listed == Some(&read),
			)?;
		}
		OK
	}

	/// What a product says of its variants, its price and whether it is sold.
	async fn products(&self) -> Result {
		let ids = &self.ids;
		let single = self.read(&ids.product).await?;
		self.expect("get", "offer", single.is_offered)?;
		let [variant] = single.variants.as_slice() else {
			bevybail!(
				"`get` gave {} variants of a product with one",
				single.variants.len()
			);
		};
		if variant.price != Price::Fixed(ids.price) {
			bevybail!(
				"`get` gave the price {:?}, not {}",
				variant.price,
				ids.price
			);
		}
		let (varied, count) = &ids.varied;
		let varied = self.read(varied).await?;
		let variants = varied
			.variants
			.iter()
			.map(|variant| variant.id.clone())
			.collect::<HashSet<_>>();
		self.expect(
			"get",
			"variants, each once",
			*count > 1
				&& variants.len() == *count
				&& varied.variants.len() == *count,
		)?;
		let Some(withdrawn) = &ids.withdrawn else {
			return OK;
		};
		let withdrawn = self.read(withdrawn).await?;
		self.expect("get", "product as withdrawn", !withdrawn.is_offered)
	}

	/// Each read, met by every way a vendor refuses one.
	async fn reads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let get = || handle.get(ids.product.clone());
		checks.read("list", || handle.list(None, None)).await?;
		checks.read("get", get).await?;
		checks.missing("get", get).await
	}

	/// What changed is told from what did not, or said to be beyond it.
	async fn changed(&self) -> Result {
		let Self {
			checks,
			mock,
			handle,
			ids,
		} = self;
		// a vendor may keep whole seconds
		let since = Timestamp::now() - Duration::from_secs(1);
		let what = "list since";
		if !handle.supports(CatalogAbility::ChangedSince) {
			checks
				.ability(what, false, handle.list(Some(since), None))
				.await?;
			return OK;
		}
		mock.happen(MockEvent::Arrives {
			resource: "catalog".into(),
		});
		let changed = checks
			.listing(what, |page| handle.list(Some(since), page))
			.await?;
		self.expect(what, "product just made", !changed.is_empty())?;
		self.expect(
			what,
			"changes alone",
			changed
				.iter()
				.all(|product| !ids.products.contains(&product.id)),
		)?;
		checks.read(what, || handle.list(Some(since), None)).await
	}

	// ---- what the checks are made of ----

	/// The product as it reads now, which must be there.
	async fn read(&self, product: &CatalogProductId) -> Result<CatalogProduct> {
		let read = self.handle.get(product.clone()).await;
		match self.checks.ok("get", read)? {
			Some(read) if read.id == *product => read.xok(),
			Some(_) => bevybail!("`get` found another product"),
			None => bevybail!("`get` finds no product `{product}`"),
		}
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::super::accounting_suite::test::*;
	use super::*;
	use serde_json::json;
	use std::sync::Arc;
	use std::sync::Mutex;
	use std::sync::MutexGuard;
	use std::sync::PoisonError;

	// ---- the adapter ----

	/// Its shop, which says what changed.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<OfficeShop>)]
	struct OfficeShop {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: OfficeFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	impl ProductTag for OfficeShop {
		const ID: &'static str = "office_shop";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(
				OfficeAccount::base()?,
				Audience::Account,
				StatusReader,
			)?;
			mount.contract(Catalog::new(OfficeShelf {
				api: OfficeApi(api),
				flaw: self.flaw,
			}))
		}
	}

	#[derive(Clone)]
	struct OfficeShelf {
		api: OfficeApi,
		flaw: OfficeFlaw,
	}

	impl OfficeShelf {
		/// The product, less a price that is not one amount where `flaw` drops
		/// what it cannot say.
		fn whole(
			flaw: OfficeFlaw,
			mut product: CatalogProduct,
		) -> CatalogProduct {
			if flaw == OfficeFlaw::Drops {
				product
					.variants
					.retain(|variant| matches!(variant.price, Price::Fixed(_)));
			}
			product
		}
	}

	impl ProductProvider for OfficeShelf {
		fn id(&self) -> &'static str { "office_shop" }
		fn describe(&self) -> String { "office shop".into() }
	}

	impl CatalogProvider for OfficeShelf {
		fn lacks(&self, _: CatalogAbility) -> Option<&'static str> { None }
		fn list(
			&self,
			since: Option<Timestamp>,
			page: Option<PageCursor>,
		) -> Reply<Paged<CatalogProduct>> {
			let flaw = self.flaw;
			let since = since.filter(|_| flaw != OfficeFlaw::ForgetsFilters);
			let listed = self.api.call::<Paged<CatalogProduct>>(
				"products",
				json!([since, page]),
				Resend::Safe,
			);
			Box::pin(async move {
				let listed = listed.await?;
				Paged {
					items: listed
						.items
						.into_iter()
						.map(|product| Self::whole(flaw, product))
						.collect(),
					next: listed.next,
				}
				.xok()
			})
		}
		fn get(
			&self,
			product: CatalogProductId,
		) -> Reply<Option<CatalogProduct>> {
			let flaw = self.flaw;
			let found = self.api.find("product", json!(product));
			Box::pin(async move {
				found.await?.map(|product| Self::whole(flaw, product)).xok()
			})
		}
	}

	// ---- its mock ----

	/// Seven products and when each last changed, the third sold by weight.
	#[derive(Clone)]
	struct ShopMock(Arc<Mutex<Vec<(Timestamp, CatalogProduct)>>>);

	impl ShopMock {
		fn new() -> Self {
			let old = Timestamp::now() - Duration::from_secs(3 * 86_400);
			let products = (1..=7).map(|index| (old, Self::product(index)));
			Self(Arc::new(Mutex::new(products.collect())))
		}

		fn price() -> Money {
			Money::from_minor_units(450, Currency::parse("USD").unwrap())
		}

		fn id(index: usize) -> CatalogProductId {
			CatalogProductId::parse(&format!("product-{index}")).unwrap()
		}

		fn product(index: usize) -> CatalogProduct {
			let count = if index == 2 { 3 } else { 1 };
			let variant = |place: usize| ProductVariant {
				id: VariantId::parse(&format!("variant-{index}-{place}"))
					.unwrap(),
				name: format!("Size {place}").into(),
				sku: None,
				price: match index {
					3 => Price::Unknown("by weight".into()),
					_ => Price::Fixed(Self::price()),
				},
			};
			CatalogProduct {
				id: Self::id(index),
				name: format!("Notebook {index}").into(),
				is_offered: index != 7,
				variants: (1..=count).map(variant).collect(),
			}
		}

		fn products(&self) -> MutexGuard<'_, Vec<(Timestamp, CatalogProduct)>> {
			self.0.lock().unwrap_or_else(PoisonError::into_inner)
		}

		fn ids(&self) -> CatalogMockIds {
			CatalogMockIds {
				products: (1..=7).map(Self::id).collect(),
				product: Self::id(1),
				price: Self::price(),
				varied: (Self::id(2), 3),
				withdrawn: Some(Self::id(7)),
			}
		}

		fn reply(&self, action: &str, body: &[u8]) -> Result<Response> {
			let products = self.products();
			match action {
				"products" => {
					let (since, page) = serde_json::from_slice::<(
						Option<Timestamp>,
						Option<PageCursor>,
					)>(body)?;
					let listed = products
						.iter()
						.filter(|(changed, _)| {
							since.is_none_or(|since| *changed >= since)
						})
						.map(|(_, product)| product.clone())
						.collect();
					Response::with_json(&OfficeReplies::page(listed, page))
				}
				"product" => {
					let id = serde_json::from_slice::<CatalogProductId>(body)?;
					match products.iter().find(|(_, held)| held.id == id) {
						Some((_, product)) => Response::with_json(product),
						None => Response::not_found().xok(),
					}
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for ShopMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<OfficeShop>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				let action = parts.path().last().cloned().unwrap_or_default();
				this.reply(&action, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			OfficeReplies::refuse(refusal)
		}
		fn happen(&self, _: MockEvent) {
			let mut products = self.products();
			let product = Self::product(products.len() + 1);
			products.push((Timestamp::now(), product));
		}
	}

	// ---- its suite ----

	async fn run(flaw: OfficeFlaw) -> Result {
		let mock = ShopMock::new();
		let ids = mock.ids();
		let scene = format!(
			r#"
<OfficeAccount bx:ref="office" name="office"/>
<OfficeShop account=$entity:office flaw={flaw:?} verbs=["catalog"]/>
"#
		);
		MockTransport::new(mock)
			.run(&scene, move |scene| async move {
				let catalog = scene.handle::<Catalog>().await?;
				Catalog::run(catalog, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: OfficeFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(OfficeFlaw::Absent).await.unwrap(); }

	/// The whole list is no answer to what changed.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_filter_forgotten() {
		found(OfficeFlaw::ForgetsFilters)
			.await
			.xpect_contains("changes alone");
	}

	/// A variant with no one price is still a variant.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_variant_dropped() {
		found(OfficeFlaw::Drops)
			.await
			.xpect_contains("itself where it has none");
	}
}
