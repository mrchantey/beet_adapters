//! What a [`WixClient`]'s store sells. A site has one of
//! [two catalogs](https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-versioning/introduction),
//! each with an API of its own, and which is asked before anything else.
//!
//! A variant is `<product>:<variant>`, Wix's own ids of the first catalog being
//! the same in every product, and the product's id alone where that catalog's
//! product has no options. The newer catalog gives every variant an id of its
//! own, which a line of an order names.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeMap;

/// Which API answers for a site's store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CatalogVersion {
	One,
	Three,
}

/// A product of the [first](https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-v1/catalog/product-object).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireProductOne {
	id: SmolStr,
	name: Option<SmolStr>,
	#[serde(default)]
	visible: bool,
	sku: Option<SmolStr>,
	price_data: Option<WirePriceOne>,
	#[serde(default)]
	product_options: Vec<WireOptionOne>,
	/// By which products are walked, given in the order they were made.
	numeric_id: Json,
	last_updated: WireTime,
	variants: Option<Vec<WireVariantOne>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePriceOne {
	currency: SmolStr,
	price: Option<Decimal>,
	/// The price where there is no discount.
	discounted_price: Option<Decimal>,
}

#[derive(Deserialize)]
struct WireOptionOne {
	name: SmolStr,
}

#[derive(Deserialize)]
struct WireVariantOne {
	id: Option<SmolStr>,
	#[serde(default)]
	choices: BTreeMap<SmolStr, SmolStr>,
	variant: Option<WireVariantDataOne>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireVariantDataOne {
	price_data: Option<WirePriceOne>,
	sku: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireProductsOne {
	#[serde(default)]
	products: Vec<WireProductOne>,
}

/// A product of the [third](https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-v3/products-v3/product-object).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireProductThree {
	id: SmolStr,
	name: Option<SmolStr>,
	#[serde(default)]
	visible: bool,
	currency: Option<SmolStr>,
	#[serde(default)]
	options: Vec<WireOptionThree>,
	variants_info: Option<WireVariantsThree>,
}

/// One as a listing has it, with no variants.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireListedThree {
	id: SmolStr,
	updated_date: WireTime,
}

#[derive(Deserialize)]
struct WireOptionThree {
	name: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireVariantsThree {
	#[serde(default)]
	variants: Vec<WireVariantThree>,
}

#[derive(Deserialize)]
struct WireVariantThree {
	id: Option<SmolStr>,
	sku: Option<SmolStr>,
	#[serde(default)]
	choices: Vec<WireChoiceThree>,
	price: Option<WirePriceThree>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireChoiceThree {
	option_choice_names: Option<WireChoiceNames>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireChoiceNames {
	option_name: Option<SmolStr>,
	choice_name: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePriceThree {
	/// What is paid now, `compareAtPrice` being what it was.
	actual_price: Option<WireAmount>,
}

#[derive(Deserialize)]
struct WireOneThree {
	product: WireProductThree,
}

/// What a variant is called, here and by a line of an order.
pub(crate) struct WixVariant;

impl WixVariant {
	/// The id of the one variant of a product without options.
	const ONLY: &'static str = "00000000-0000-0000-0000-000000000000";

	/// Under its product, or as its product where `is_only` or Wix names none.
	pub fn id(
		product: &str,
		variant: Option<&str>,
		is_only: bool,
	) -> Result<VariantId> {
		match variant
			.filter(|id| !is_only && !id.is_empty() && *id != Self::ONLY)
		{
			Some(variant) => VariantId::parse(&format!("{product}:{variant}")),
			None => VariantId::parse(product),
		}
	}

	/// Its choices in the order the product has its options, or the product's
	/// own name where it has none.
	fn name(choices: Vec<SmolStr>, product: &SmolStr) -> SmolStr {
		let choices = choices
			.into_iter()
			.filter(|choice| !choice.is_empty())
			.collect::<Vec<_>>();
		match choices.is_empty() {
			true => product.clone(),
			false => choices.join(", ").into(),
		}
	}
}

impl WirePriceOne {
	fn read(price: Option<&Self>) -> Result<Price> {
		let said = price.and_then(|price| {
			let amount =
				price.discounted_price.as_ref().or(price.price.as_ref())?;
			Some((amount, &price.currency))
		});
		match said {
			Some((amount, currency)) => {
				Price::Fixed(amount.to_money(Currency::parse(currency)?)?)
			}
			None => Price::Unknown("no price is said".into()),
		}
		.xok()
	}
}

impl WireProductOne {
	/// Its place in the walk of them all, a number written either way.
	fn place(&self) -> Option<SmolStr> {
		match &self.numeric_id {
			Json::Number(number) => Some(number.to_string().into()),
			Json::String(number) => Some(number.into()),
			_ => None,
		}
	}

	fn read(self) -> Result<CatalogProduct> {
		let name = WireText::read(self.name).unwrap_or_else(|| self.id.clone());
		let held = self.variants.unwrap_or_default();
		let is_only = self.product_options.is_empty();
		let mut variants = held
			.into_iter()
			.map(|mut held| {
				let data = held.variant.as_ref();
				let price = data
					.and_then(|data| data.price_data.as_ref())
					.or(self.price_data.as_ref());
				ProductVariant {
					id: WixVariant::id(&self.id, held.id.as_deref(), is_only)?,
					price: WirePriceOne::read(price)?,
					sku: WireText::read(data.and_then(|data| data.sku.clone()))
						.or(WireText::read(self.sku.clone())),
					name: WixVariant::name(
						self.product_options
							.iter()
							.filter_map(|option| {
								held.choices.remove(&option.name)
							})
							.collect(),
						&name,
					),
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		if variants.is_empty() {
			variants.push(ProductVariant {
				id: WixVariant::id(&self.id, None, true)?,
				name: name.clone(),
				price: WirePriceOne::read(self.price_data.as_ref())?,
				sku: WireText::read(self.sku),
			});
		}
		CatalogProduct {
			id: CatalogProductId::parse(&self.id)?,
			name,
			is_offered: self.visible,
			variants,
		}
		.xok()
	}
}

impl WireProductThree {
	fn read(self) -> Result<CatalogProduct> {
		let name = WireText::read(self.name).unwrap_or_else(|| self.id.clone());
		let currency =
			self.currency.as_deref().map(Currency::parse).transpose()?;
		let price = |held: Option<WirePriceThree>| -> Result<Price> {
			match (held.and_then(|held| held.actual_price), currency) {
				(Some(price), Some(currency)) => {
					Price::Fixed(price.read(currency)?)
				}
				_ => Price::Unknown("no price is said".into()),
			}
			.xok()
		};
		let mut variants = self
			.variants_info
			.map(|held| held.variants)
			.unwrap_or_default()
			.into_iter()
			.map(|variant| {
				// its choices in the order the product has its options
				let mut choices = variant
					.choices
					.into_iter()
					.filter_map(|choice| choice.option_choice_names)
					.collect::<Vec<_>>();
				choices.sort_by_key(|choice| {
					self.options
						.iter()
						.position(|option| option.name == choice.option_name)
						.unwrap_or(usize::MAX)
				});
				ProductVariant {
					id: WixVariant::id(
						&self.id,
						variant.id.as_deref(),
						false,
					)?,
					name: WixVariant::name(
						choices
							.into_iter()
							.filter_map(|choice| choice.choice_name)
							.collect(),
						&name,
					),
					price: price(variant.price)?,
					sku: WireText::read(variant.sku),
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		if variants.is_empty() {
			variants.push(ProductVariant {
				id: WixVariant::id(&self.id, None, true)?,
				name: name.clone(),
				price: price(None)?,
				sku: None,
			});
		}
		CatalogProduct {
			id: CatalogProductId::parse(&self.id)?,
			name,
			is_offered: self.visible,
			variants,
		}
		.xok()
	}
}

impl WixClient {
	/// How many of the third catalog are listed at once, each being read alone
	/// for its variants.
	const READ_AT_ONCE: usize = 25;
	/// How many of the first are, the most it gives.
	const PAGE_ONE: usize = 100;

	/// By [Get Catalog Version](https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-versioning/get-catalog-version).
	async fn catalog_version(&self) -> Result<CatalogVersion> {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct WireVersion {
			catalog_version: SmolStr,
		}
		const ACTION: &str = "read catalog version";
		let version = self
			.read::<WireVersion>(
				ACTION,
				Request::get("stores/v3/provision/version"),
			)
			.await?
			.catalog_version;
		let refuse = |message| {
			Err(Self::failure(ACTION, ApiFailureKind::Invalid, message))
		};
		match version.as_str() {
			"V1_CATALOG" => CatalogVersion::One.xok(),
			"V3_CATALOG" => CatalogVersion::Three.xok(),
			"STORES_NOT_INSTALLED" => {
				refuse("the site has no store: add Wix Stores to it".into())
			}
			version => refuse(format!(
				"the site's catalog is `{version}`, which this does not know"
			)),
		}
	}

	/// The catalog a page is of and its own cursor, which the first page asks
	/// for.
	async fn catalog_page(
		&self,
		page: Option<&PageCursor>,
	) -> Result<(CatalogVersion, Option<PageCursor>)> {
		let Some(page) = page else {
			return (self.catalog_version().await?, None).xok();
		};
		let (version, cursor) = match page.as_str().split_once(':') {
			Some(("v1", cursor)) => (CatalogVersion::One, cursor),
			Some(("v3", cursor)) => (CatalogVersion::Three, cursor),
			_ => bevybail!("`{}` is no page of products", page.as_str()),
		};
		(version, Some(PageCursor::new(cursor))).xok()
	}

	/// Those of the first catalog that `filter` matches, in the order they were
	/// made, by [Query Products](https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-v1/catalog/query-products),
	/// whose filter and sort are each JSON within a text.
	async fn products_one(
		&self,
		action: &'static str,
		filter: Json,
	) -> Result<Vec<WireProductOne>> {
		let request = Request::post("stores-reader/v1/products/query")
			.with_json_body(&json!({
				"query": {
					"filter": filter.to_string(),
					"sort": json!([{ "numericId": "asc" }]).to_string(),
					"paging": { "limit": Self::PAGE_ONE, "offset": 0 },
				},
				"includeVariants": true,
				"includeHiddenProducts": true,
			}))?;
		self.read::<WireProductsOne>(action, request)
			.await?
			.products
			.xok()
	}

	/// A page of the first catalog, those after the one the page names, since
	/// an offset would pass one over where another was removed.
	async fn page_one(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<WireProductOne>> {
		const ACTION: &str = "list products";
		let mut filter = json!({});
		if let Some(page) = &page {
			let last = page.as_str().parse::<u64>()?;
			filter["numericId"] = json!({ "$gt": last });
		}
		if let Some(since) = since {
			filter["lastUpdated"] = json!({ "$gte": since.format_iso8601() });
		}
		let items = self.products_one(ACTION, filter).await?;
		let last = items.last().and_then(WireProductOne::place);
		let next = match (items.len() < Self::PAGE_ONE, last) {
			(true, _) => None,
			(false, Some(last))
				if page.is_none_or(|page| page.as_str() != last) =>
			{
				Some(PageCursor::new(format!("v1:{last}")))
			}
			_ => {
				return Err(Self::failure(
					ACTION,
					ApiFailureKind::Invalid,
					"there is another page, and nothing says where",
				));
			}
		};
		Paged { items, next }.xok()
	}

	/// A page of the third, as a listing has it.
	async fn page_three(
		&self,
		size: usize,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<WireListedThree>> {
		let listing = Listing::new(
			"list products",
			"stores/v3/products/query",
			match since {
				Some(_) => "updatedDate",
				None => "createdDate",
			},
		)
		.sized(size)
		.since("updatedDate", since);
		let found = self.page(&listing, page.as_ref()).await?;
		Paged {
			items: found.items,
			next: found.next.map(|cursor| {
				PageCursor::new(format!("v3:{}", cursor.as_str()))
			}),
		}
		.xok()
	}

	async fn product_three(&self, id: &str) -> Result<Option<CatalogProduct>> {
		self.find::<WireOneThree>("get product", "stores/v3/products", id, &[
			("fields", "CURRENCY"),
			("fields", "VARIANT_OPTION_CHOICE_NAMES"),
		])
		.await?
		.map(|found| found.product.read())
		.transpose()
	}

	/// Each product changed since, for a feed, with none of its variants.
	pub(crate) async fn products_changed(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let (version, page) = self.catalog_page(page.as_ref()).await?;
		match version {
			CatalogVersion::One => {
				self.page_one(since, page)
					.await?
					.map(|product| ModifiedItem {
						id: product.id,
						modified: product.last_updated.0,
					})
			}
			CatalogVersion::Three => self
				.page_three(Self::PAGE_ONE, since, page)
				.await?
				.map(|product| ModifiedItem {
					id: product.id,
					modified: product.updated_date.0,
				}),
		}
		.xok()
	}
}

impl CatalogProvider for WixClient {
	fn lacks(&self, _: CatalogAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			let (version, page) = this.catalog_page(page.as_ref()).await?;
			if version == CatalogVersion::One {
				return this
					.page_one(since, page)
					.await?
					.try_map(WireProductOne::read);
			}
			let Paged { items, next } =
				this.page_three(Self::READ_AT_ONCE, since, page).await?;
			let items = async_ext::try_join_all_bounded(
				3,
				items.into_iter().map(|product| {
					let this = this.clone();
					async move { this.product_three(&product.id).await }
				}),
			)
			.await?
			.into_iter()
			// one removed since it was listed
			.flatten()
			.collect();
			Paged { items, next }.xok()
		})
	}

	fn get(&self, product: CatalogProductId) -> Reply<Option<CatalogProduct>> {
		let this = self.clone();
		Box::pin(async move {
			const ACTION: &str = "get product";
			let id = product.as_str();
			if Self::found(Self::checked_id(ACTION, id))?.is_none() {
				return None.xok();
			}
			let version = Self::found(this.catalog_version().await)?;
			match version {
				None => None.xok(),
				Some(CatalogVersion::Three) => this.product_three(id).await,
				// read alone it says none of its variants
				Some(CatalogVersion::One) => {
					let filter = json!({ "id": { "$eq": id } });
					Self::found(this.products_one(ACTION, filter).await)?
						.unwrap_or_default()
						.into_iter()
						.next()
						.map(WireProductOne::read)
						.transpose()
				}
			}
		})
	}
}
