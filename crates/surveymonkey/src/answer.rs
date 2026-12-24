//! What was answered, each id read by the survey it was asked in.
use crate::question::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

impl AskedSurvey {
	/// Whether every id `response` names is one this has.
	pub fn knows(&self, response: &WireResponse) -> bool {
		let asked = || self.wire.pages.iter().flat_map(|page| &page.questions);
		response
			.pages
			.iter()
			.flat_map(|page| &page.questions)
			.all(|answered| {
				let Some(question) =
					asked().find(|question| question.id == answered.id)
				else {
					return false;
				};
				let options = &question.answers;
				let is_among = |id: &SmolStr, options: &[WireOption]| {
					id.is_empty()
						|| options.iter().any(|option| option.id == *id)
				};
				answered.answers.iter().filter_map(WireAnswer::of).all(
					|answer| {
						// a contact's part may be among the choices
						(is_among(&answer.row_id, &options.rows)
							|| is_among(&answer.row_id, &options.choices))
							&& is_among(&answer.other_id, &options.other)
							&& (is_among(&answer.choice_id, &options.choices)
								|| options.cols.iter().any(|col| {
									is_among(&answer.choice_id, &col.choices)
								}))
					},
				)
			})
	}

	/// A response in the contract's words, one to a question since taken out
	/// being left out with it.
	pub fn read(
		&self,
		response: WireResponse,
		form: &FormId,
	) -> Result<FormResponse> {
		let mut answers = Map::default();
		for answered in response.pages.iter().flat_map(|page| &page.questions) {
			for part in self
				.parts
				.iter()
				.filter(|part| part.question == answered.id)
			{
				if let Some(value) = part.read(&answered.answers)? {
					answers.insert(part.key.clone(), value);
				}
			}
		}
		for name in self.wire.custom_variables.keys() {
			let value = response.custom_variables.get(name).map(text_of);
			if let Some(value) = value.filter(|value| !value.is_empty()) {
				answers.insert(Self::variable_key(name), Value::Str(value));
			}
		}
		FormResponse {
			id: FormResponseId::parse(&response.id)?,
			form: form.clone(),
			submitted: response.submitted()?,
			answers,
		}
		.xok()
	}
}

impl WireAnswer {
	/// `None` for a shape that is not documented.
	fn of(value: &Json) -> Option<Self> {
		serde_json::from_value(value.clone()).ok()
	}
}

impl AskedPart {
	/// What was answered to it among `answers`, `None` where nothing was.
	fn read(&self, answers: &[Json]) -> Result<Option<Value>> {
		if answers.is_empty() {
			return None.xok();
		}
		if self.kind == AskedKind::Other {
			return Value::from_serde(answers)?.xsome().xok();
		}
		// 1. those naming its row, its column and its box
		let said = answers
			.iter()
			.filter_map(WireAnswer::of)
			.filter(|answer| {
				(self.row.is_empty()
					|| self.row == answer.row_id
					// a contact's part, named as a choice
					|| (answer.row_id.is_empty()
						&& self.row == answer.choice_id))
					&& (self.col.is_empty() || self.col == answer.col_id)
					&& match self.comment.is_empty() {
						true => {
							answer.other_id.is_empty() || self.takes_other()
						}
						false => self.comment == answer.other_id,
					}
			})
			.collect::<Vec<_>>();
		let Some(first) = said.first() else {
			return None.xok();
		};
		// 2. as its kind has it
		let list = |items: Vec<SmolStr>| {
			(!items.is_empty()).then(|| {
				Value::List(items.into_iter().map(Value::Str).collect())
			})
		};
		let typed = |value: Option<Value>| {
			(!first.text.is_empty())
				.then(|| value.unwrap_or_else(|| first.text.clone().into()))
		};
		match self.kind {
			AskedKind::Text { .. } if !self.comment.is_empty() => {
				self.commented(&said).map(Value::Str)
			}
			AskedKind::Text { .. } | AskedKind::Email => typed(None),
			AskedKind::Number { .. } => {
				typed(first.text.trim().parse::<f64>().ok().map(Value::Float))
			}
			AskedKind::Moment(moment) => {
				typed(moment.read(&first.text).map(Value::Str))
			}
			AskedKind::Files => {
				let files =
					said.iter()
						.filter(|answer| !answer.download_url.is_empty())
						.map(|answer| {
							FormFile {
								source: FormFileSource::Url(Url::parse(
									&answer.download_url,
								)?),
								name: None,
								media_type: (!answer.content_type.is_empty())
									.then(|| {
										MediaType::from_content_type(
											&answer.content_type,
										)
									}),
							}
							.xok()
						})
						.collect::<Result<Vec<_>>>()?;
				match files.is_empty() {
					true => None,
					false => FormFile::answer(&files)?.xsome(),
				}
			}
			AskedKind::Choice { .. } => self.label(first).map(Value::Str),
			AskedKind::Choices { .. } => {
				list(said.iter().filter_map(|said| self.label(said)).collect())
			}
			AskedKind::Rating => {
				let choice = self.choice(first);
				match choice.and_then(|choice| choice.weight) {
					Some(weight) => Value::Float(weight).xsome(),
					// that it does not apply
					None => choice.map(|choice| Value::Str(choice.label())),
				}
			}
			AskedKind::Ranking => list(self.ranked(&said)),
			AskedKind::Other => None,
		}
		.xok()
	}

	/// Whether what is typed in the box is one of its answers.
	fn takes_other(&self) -> bool {
		matches!(
			self.kind,
			AskedKind::Choice { is_open: true }
				| AskedKind::Choices { is_open: true }
		)
	}

	fn choice(&self, answer: &WireAnswer) -> Option<&WireOption> {
		self.choices
			.iter()
			.find(|choice| choice.id == answer.choice_id)
	}

	/// The words of the choice picked, or those typed, or the id of one since
	/// taken out.
	fn label(&self, answer: &WireAnswer) -> Option<SmolStr> {
		match self.choice(answer) {
			Some(choice) => choice.label(),
			None if answer.text.is_empty() => answer.choice_id.clone(),
			None => answer.text.clone(),
		}
		.xsome()
		.filter(|label| !label.is_empty())
	}

	/// All that was typed beside the choices, by the row where each has a box.
	fn commented(&self, said: &[WireAnswer]) -> Option<SmolStr> {
		let comments = said
			.iter()
			.filter(|answer| !answer.text.is_empty())
			.map(|answer| {
				match self.rows.iter().find(|row| row.id == answer.row_id) {
					Some(row) => format!("{}: {}", row.label(), answer.text),
					None => answer.text.to_string(),
				}
			})
			.collect::<Vec<_>>()
			.join("\n");
		(!comments.is_empty()).then(|| comments.into())
	}

	/// The rows by the place each was given, those it was said not to apply to
	/// left out.
	fn ranked(&self, said: &[WireAnswer]) -> Vec<SmolStr> {
		let mut places = said
			.iter()
			.filter_map(|answer| {
				let place = self.choice(answer)?;
				let row =
					self.rows.iter().find(|row| row.id == answer.row_id)?;
				(!place.is_na).then(|| (place.position, row.label()))
			})
			.collect::<Vec<_>>();
		places.sort_by_key(|(place, _)| *place);
		places.into_iter().map(|(_, row)| row).collect()
	}
}

impl AskedMoment {
	/// `12/31/2015 11:59 PM` in ISO 8601, `None` where it is no such thing.
	fn read(self, text: &str) -> Option<SmolStr> {
		let text = text.trim();
		match self {
			Self::Day { is_day_first } => Self::day(text, is_day_first)?,
			Self::Time => Self::time(text)?,
			Self::DayTime { is_day_first } => {
				let (day, time) = text.split_once(' ')?;
				let day = Self::day(day, is_day_first)?;
				format!("{day}T{}", Self::time(time)?)
			}
		}
		.xmap(SmolStr::from)
		.xsome()
	}

	fn day(text: &str, is_day_first: bool) -> Option<String> {
		let mut parts = text.split('/').map(|part| part.parse::<u32>().ok());
		let (first, second) = (parts.next()??, parts.next()??);
		let year = parts.next()??;
		let (month, day) = match is_day_first {
			true => (second, first),
			false => (first, second),
		};
		let is_day = parts.next().is_none()
			&& (1..=12).contains(&month)
			&& (1..=31).contains(&day)
			&& (1_000..10_000).contains(&year);
		is_day.then(|| format!("{year}-{month:02}-{day:02}"))
	}

	fn time(text: &str) -> Option<String> {
		let (clock, half) = match text.trim().split_once(' ') {
			Some((clock, half)) => (clock, half.trim().to_ascii_uppercase()),
			None => (text.trim(), String::new()),
		};
		let (hour, minute) = clock.split_once(':')?;
		let (hour, minute) =
			(hour.parse::<u32>().ok()?, minute.parse::<u32>().ok()?);
		let hour = match half.as_str() {
			"" => hour,
			"AM" if (1..=12).contains(&hour) => hour % 12,
			"PM" if (1..=12).contains(&hour) => hour % 12 + 12,
			_ => return None,
		};
		(hour < 24 && minute < 60).then(|| format!("{hour:02}:{minute:02}"))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_a_moment() {
		let us = AskedMoment::DayTime {
			is_day_first: false,
		};
		for (moment, text, expected) in [
			(us, "12/31/2015 11:59 PM", Some("2015-12-31T23:59")),
			(us, "1/2/2027 12:05 AM", Some("2027-01-02T00:05")),
			(us, "31/12/2015 11:59 PM", None),
			(us, "12/31/2015", None),
			(
				AskedMoment::Day { is_day_first: true },
				"31/12/2015",
				Some("2015-12-31"),
			),
			(AskedMoment::Time, "2:10 PM", Some("14:10")),
			(AskedMoment::Time, "14:10", Some("14:10")),
			(AskedMoment::Time, "14:10 PM", None),
			(AskedMoment::Time, "soon", None),
		] {
			moment.read(text).as_deref().xpect_eq(expected);
		}
	}
}
