//! [`MarkupDocument`], a document of nothing but text and markup.
use beet::prelude::*;

/// A document given whole, ie one an agent wrote, holding text and markup
/// alone, since building anything else it declares would run it here.
#[derive(Debug, Clone)]
pub struct MarkupDocument {
	/// What it says of itself, ie its frontmatter.
	pub meta: DocMeta,
	body: SceneBody,
}

impl MarkupDocument {
	/// Read by whichever parser of `world` reads its media type.
	///
	/// # Errors
	/// Errors where none does, and where it declares more than text and markup.
	pub fn parse(world: &World, document: &MediaBytes) -> Result<Self> {
		// a text type nothing reads would pass as plain text, its frontmatter
		// and all
		let parsers = DocParsers::of(world);
		if !parsers.reads(document.media_type()) {
			bevybail!("nothing here reads {}", document.media_type());
		}
		let body = parsers.body(document)?;
		Self::require_markup(&body)?;
		let types = world.resource::<AppTypeRegistry>().clone();
		let meta = match body.entities.first() {
			Some((_, root)) => {
				BodyComponents::get::<DocMeta>(root, &types.read())?
			}
			None => None,
		}
		.unwrap_or_default();
		Self { meta, body }.xok()
	}

	fn require_markup(body: &SceneBody) -> Result {
		let markup = [
			DefId::of::<ChildOf>(),
			DefId::of::<AttributeOf>(),
			DefId::of::<Element>(),
			DefId::of::<Attribute>(),
			DefId::of::<Value>(),
			DefId::of::<Comment>(),
		];
		let refuse = |name: &str| {
			bevyhow!(
				"a document is text and markup alone here, and this one \
				 declares `{name}`"
			)
		};
		if let Some(name) = body.resources.keys().next() {
			return Err(refuse(name));
		}
		for (index, entity) in body.entities.values().enumerate() {
			let meta = match index {
				0 => entity.key_of::<DocMeta>(),
				_ => None,
			};
			if let Some(name) = entity.keys().find(|name| {
				Some(*name) != meta
					&& !markup.iter().any(|def| def.as_str() == name.as_str())
			}) {
				return Err(refuse(name));
			}
		}
		OK
	}

	/// The text of every attribute called `name`, ie each `src`.
	pub fn attributes(&self, name: &str) -> Vec<SmolStr> {
		self.body
			.entities
			.values()
			.filter(|entity| {
				entity
					.get_typed::<Attribute>()
					.is_ok_and(|attribute| attribute.as_str() == name)
			})
			.filter_map(|entity| match entity.get_typed::<Value>() {
				Ok(Value::Str(text)) => Some(text.as_str().into()),
				_ => None,
			})
			.collect()
	}

	/// What `read` makes of its root, built for as long as that takes and gone
	/// again.
	pub fn with_tree<T>(
		self,
		world: &mut World,
		read: impl FnOnce(&mut World, Entity) -> Result<T>,
	) -> Result<T> {
		let root = world.spawn_empty().id();
		let built = world
			.entity_mut(root)
			.insert_template(self.body)
			.map(|_| ());
		let answer = built.and_then(|_| read(world, root));
		world.entity_mut(root).despawn();
		answer
	}
}
