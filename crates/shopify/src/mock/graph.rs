//! [`Document`], as much of
//! [GraphQL](https://spec.graphql.org/October2021/) as a shop is asked in.
use serde_json::Map as JsonMap;
use serde_json::Value as Json;
use serde_json::json;

/// What one document asks, its fragments spread and its variables filled in.
#[derive(Debug)]
pub struct Document {
	pub is_mutation: bool,
	pub name: String,
	pub fields: Vec<Field>,
}

#[derive(Debug, Clone)]
pub struct Field {
	pub name: String,
	pub arguments: Json,
	/// The arguments of its directive, ie the key of `@idempotent(key: $key)`.
	pub directive: Json,
	pub fields: Vec<Field>,
}

/// Reads tokens, one after another.
struct Tokens<'a> {
	rest: std::iter::Peekable<std::vec::IntoIter<String>>,
	variables: &'a Json,
	/// Each fragment's selection, read with no spread in it filled.
	fragments: Vec<(String, Vec<Field>)>,
}

impl Document {
	pub fn read(source: &str, variables: &Json) -> Self {
		// 1. fragments first, the last to be written needing no other
		let tokens = Self::tokens(source);
		let places = tokens
			.iter()
			.enumerate()
			.filter(|(_, token)| *token == "fragment")
			.map(|(place, _)| place)
			.collect::<Vec<_>>();
		let mut end = tokens.len();
		let mut fragments = Vec::new();
		for place in places.into_iter().rev() {
			let mut reader = Tokens {
				rest: tokens[place..end].to_vec().into_iter().peekable(),
				variables,
				fragments: core::mem::take(&mut fragments),
			};
			reader.expect("fragment");
			let name = reader.next();
			reader.expect("on");
			reader.next();
			let fields = reader.fields();
			fragments = reader.fragments;
			fragments.push((name, fields));
			end = place;
		}
		// 2. then what is asked
		let mut reader = Tokens {
			rest: tokens[..end].to_vec().into_iter().peekable(),
			variables,
			fragments,
		};
		let is_mutation = match reader.next().as_str() {
			"mutation" => true,
			"query" => false,
			other => panic!("a document of kind `{other}`"),
		};
		let name = reader.next();
		if reader.is("(") {
			while reader.next() != ")" {}
		}
		let fields = reader.fields();
		assert!(reader.rest.next().is_none(), "more after the document");
		Self {
			is_mutation,
			name,
			fields,
		}
	}

	fn tokens(source: &str) -> Vec<String> {
		let mut tokens = Vec::new();
		let mut chars = source.chars().peekable();
		while let Some(char) = chars.next() {
			let is_word = |char: &char| {
				char.is_ascii_alphanumeric() || matches!(char, '_' | '$' | '@')
			};
			match char {
				char if char.is_whitespace() || char == ',' => {}
				'"' => {
					let text = chars.by_ref().take_while(|char| *char != '"');
					tokens.push(format!("\"{}", text.collect::<String>()));
				}
				'.' => {
					chars.next();
					chars.next();
					tokens.push("...".into());
				}
				char if is_word(&char) => {
					let mut word = String::from(char);
					while let Some(char) = chars.next_if(&is_word) {
						word.push(char);
					}
					tokens.push(word);
				}
				char => tokens.push(char.into()),
			}
		}
		tokens
	}
}

impl Tokens<'_> {
	fn next(&mut self) -> String {
		self.rest.next().expect("the document ends early")
	}
	fn is(&mut self, token: &str) -> bool {
		self.rest.peek().is_some_and(|next| next == token)
	}
	fn expect(&mut self, token: &str) {
		assert_eq!(self.next(), token);
	}

	/// What is between `{` and `}`.
	fn fields(&mut self) -> Vec<Field> {
		self.expect("{");
		let mut fields = Vec::new();
		while !self.is("}") {
			let name = self.next();
			if name == "..." {
				let name = self.next();
				let (_, spread) = self
					.fragments
					.iter()
					.find(|(held, _)| *held == name)
					.unwrap_or_else(|| panic!("no fragment `{name}`"));
				fields.extend(spread.clone());
				continue;
			}
			let arguments = self.arguments();
			let mut directive = Json::Null;
			if self.rest.peek().is_some_and(|next| next.starts_with('@')) {
				let name = self.next();
				directive = json!({ "name": name, "with": self.arguments() });
			}
			fields.push(Field {
				name,
				arguments,
				directive,
				fields: match self.is("{") {
					true => self.fields(),
					false => Vec::new(),
				},
			});
		}
		self.expect("}");
		fields
	}

	fn arguments(&mut self) -> Json {
		match self.is("(") {
			true => {
				self.next();
				self.pairs(")")
			}
			false => json!({}),
		}
	}

	fn pairs(&mut self, end: &str) -> Json {
		let mut pairs = JsonMap::new();
		while !self.is(end) {
			let key = self.next();
			self.expect(":");
			pairs.insert(key, self.value());
		}
		self.expect(end);
		Json::Object(pairs)
	}

	fn value(&mut self) -> Json {
		let token = self.next();
		if let Some(text) = token.strip_prefix('"') {
			return text.into();
		}
		if let Some(name) = token.strip_prefix('$') {
			return self.variables.get(name).cloned().unwrap_or_default();
		}
		match token.as_str() {
			"{" => self.pairs("}"),
			"[" => {
				let mut items = Vec::new();
				while !self.is("]") {
					items.push(self.value());
				}
				self.expect("]");
				items.into()
			}
			"true" => true.into(),
			"false" => false.into(),
			"null" => Json::Null,
			// a number, or an enum's own word
			token => match token.parse::<i64>() {
				Ok(number) => number.into(),
				Err(_) => token.into(),
			},
		}
	}
}
