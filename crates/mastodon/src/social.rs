//! [`MastodonSocial`], an account's posts on the `social` contract.
use crate::api::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::borrow::Cow;

#[derive(Debug, Clone)]
pub(crate) struct MastodonSocial {
	pub api: MastodonApi,
	/// The most characters of a post.
	pub longest_text: usize,
}

impl MastodonSocial {
	/// The most images of a post, by
	/// [Files](https://docs.joinmastodon.org/user/posting/#media).
	const MOST_IMAGES: usize = 4;
	/// The most characters of a file's description, by
	/// [Instance](https://docs.joinmastodon.org/entities/Instance/).
	const LONGEST_ALT: usize = 1_500;
	/// The soonest a post may be scheduled, "at least 5 minutes in the future"
	/// ([Post a new status](https://docs.joinmastodon.org/methods/statuses/#create)).
	const SOONEST: Duration = Duration::from_secs(5 * 60);

	fn refused(
		reason: SocialRefusal,
		message: impl Into<SmolStr>,
	) -> BevyError {
		SocialRefused {
			reason,
			message: message.into(),
		}
		.into()
	}

	/// The server's refusal as what it refused, `invalid` being what it takes
	/// no other of, any other error as it is.
	fn explain(err: BevyError, invalid: SocialRefusal) -> BevyError {
		let Some(ApiError { failure, .. }) = err.downcast_ref::<ApiError>()
		else {
			return err;
		};
		let reason = match failure.kind {
			ApiFailureKind::Invalid => invalid,
			ApiFailureKind::Forbidden | ApiFailureKind::MissingScope => {
				SocialRefusal::NotAllowed
			}
			_ => return err,
		};
		Self::refused(reason, failure.message.as_str())
	}

	/// What a post says, a link it embeds being the last of its text, from
	/// which the server makes its card.
	fn text(post: &SocialPost) -> Cow<'_, str> {
		match &post.embed {
			Some(SocialEmbed::Link(url)) if post.text.trim().is_empty() => {
				url.to_string().into()
			}
			Some(SocialEmbed::Link(url)) => {
				format!("{}\n\n{url}", post.text.trim_end()).into()
			}
			_ => post.text.as_str().into(),
		}
	}

	/// Refuse images no server takes together.
	fn check_images(images: &[SocialImage]) -> Result {
		if images.len() > Self::MOST_IMAGES {
			return Err(Self::refused(
				SocialRefusal::Media,
				format!(
					"{} images, and a post holds at most {}",
					images.len(),
					Self::MOST_IMAGES
				),
			));
		}
		let mut gifs = 0;
		for image in images {
			let path = image.blob.path();
			let media = MastodonApi::media_type(path.as_str());
			if media == MediaType::Gif {
				gifs += 1;
			}
			// those of the posting page, one of no known type being the
			// server's to judge
			let is_taken = match &media {
				MediaType::Png
				| MediaType::Jpeg
				| MediaType::Gif
				| MediaType::Webp
				| MediaType::Avif
				| MediaType::Bytes => true,
				MediaType::Other(name) => name.starts_with("image/"),
				_ => false,
			};
			if !is_taken {
				return Err(Self::refused(
					SocialRefusal::Media,
					format!(
						"`{path}` is not a PNG, JPEG, HEIF, WEBP, AVIF or GIF"
					),
				));
			}
			if image.alt_text.chars().count() > Self::LONGEST_ALT {
				return Err(Self::refused(
					SocialRefusal::Media,
					format!(
						"the alt text of `{path}` is over {} characters",
						Self::LONGEST_ALT
					),
				));
			}
		}
		match gifs > 1 {
			true => Err(Self::refused(
				SocialRefusal::Media,
				"a post holds one GIF at most",
			)),
			false => OK,
		}
	}
}

/// How a server counts the characters of a post, by
/// [Text](https://docs.joinmastodon.org/user/posting/#text): each link as 23,
/// and a mention without where its account is.
pub(crate) struct CountedText;

impl CountedText {
	const LINK: &'static str = "-----------------------";

	/// `text` with each link and mention as long as it is counted.
	pub fn of(text: &str) -> String {
		text.split_inclusive(char::is_whitespace)
			.map(Self::word)
			.collect()
	}

	fn word(word: &str) -> Cow<'_, str> {
		// 1. a link, up to what closes a sentence after it
		let link = ["https://", "http://"]
			.into_iter()
			.filter_map(|scheme| word.find(scheme))
			.min();
		if let Some(start) = link {
			let end = word
				.trim_end_matches(|char: char| {
					char.is_whitespace() || ".,;:!?)]}'\"".contains(char)
				})
				.len()
				.max(start);
			return format!("{}{}{}", &word[..start], Self::LINK, &word[end..])
				.into();
		}
		// 2. a mention of somebody on another server
		let Some((before, rest)) = word.split_once('@') else {
			return word.into();
		};
		let Some((name, host)) = rest.split_once('@') else {
			return word.into();
		};
		let is_name = !name.is_empty()
			&& name
				.chars()
				.all(|char| char.is_ascii_alphanumeric() || char == '_');
		let is_mention = is_name && !before.ends_with(char::is_alphanumeric);
		let rest = host.trim_start_matches(|char: char| {
			char.is_alphanumeric() || matches!(char, '.' | '-')
		});
		// a full stop after the domain ends the sentence, and is counted
		let domain =
			host[..host.len() - rest.len()].trim_end_matches(['.', '-']);
		let after = &host[domain.len()..];
		match is_mention && !domain.is_empty() {
			true => format!("{before}@{name}{after}").into(),
			false => word.into(),
		}
	}
}

impl ProductProvider for MastodonSocial {
	fn id(&self) -> &'static str { Mastodon::ID }
	fn describe(&self) -> String { "mastodon account".into() }
}

impl SocialProvider for MastodonSocial {
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
		match ability {
			SocialAbility::TextAlone
			| SocialAbility::Link
			| SocialAbility::Images
			| SocialAbility::PrivateImages
			| SocialAbility::Video
			| SocialAbility::Schedule
			| SocialAbility::Remove => None,
		}
	}

	fn text_limit(&self) -> TextLimit {
		TextLimit {
			chars: self.longest_text,
			..TextLimit::UNLIMITED
		}
	}

	fn counted<'a>(&self, post: &'a SocialPost) -> Cow<'a, str> {
		CountedText::of(&Self::text(post)).into()
	}

	fn check(&self, post: &SocialPost, time: PublishTime) -> Result {
		// 1. a title
		if post.title.is_some() {
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				"Mastodon shows no title: a link's card has the page's own",
			));
		}
		// 2. its files, one of an unknown type being the server's to judge
		match &post.embed {
			Some(SocialEmbed::Images(images)) => Self::check_images(images)?,
			Some(SocialEmbed::Video(blob)) => {
				let media = MastodonApi::media_type(blob.path().as_str());
				let is_taken = match &media {
					MediaType::Bytes => true,
					MediaType::Other(name) => name.starts_with("video/"),
					media => media.is_video(),
				};
				if !is_taken {
					return Err(Self::refused(
						SocialRefusal::Media,
						format!("`{}` is not a video", blob.path()),
					));
				}
			}
			Some(SocialEmbed::Link(_)) | None => {}
		}
		// 3. when it goes out
		if let PublishTime::At(at) = time
			&& at < Timestamp::now() + Self::SOONEST
		{
			return Err(Self::refused(
				SocialRefusal::NotAllowed,
				"a post is scheduled at least 5 minutes ahead",
			));
		}
		OK
	}

	fn prepare(
		&self,
		post: SocialPost,
		time: PublishTime,
	) -> Reply<PreparedSocialPost> {
		let this = self.clone();
		Box::pin(async move {
			let files = match &post.embed {
				Some(SocialEmbed::Images(images)) => images
					.iter()
					.map(|image| (&image.blob, Some(image.alt_text.as_str())))
					.collect(),
				Some(SocialEmbed::Video(blob)) => vec![(blob, None)],
				Some(SocialEmbed::Link(_)) | None => Vec::new(),
			};
			let mut upload_ids = Vec::new();
			for (blob, description) in files {
				let id =
					this.api.upload(blob, description).await.map_err(
						|err| Self::explain(err, SocialRefusal::Media),
					)?;
				upload_ids.push(id);
			}
			PreparedSocialPost {
				post,
				time,
				upload_ids,
			}
			.xok()
		})
	}

	fn publish(
		&self,
		prepared: PreparedSocialPost,
		token: CallToken,
	) -> Reply<SocialReceipt> {
		let this = self.clone();
		Box::pin(async move {
			let PreparedSocialPost {
				post,
				time,
				upload_ids,
			} = prepared;
			let files = match &post.embed {
				Some(SocialEmbed::Images(images)) => images.len(),
				Some(SocialEmbed::Video(_)) => 1,
				Some(SocialEmbed::Link(_)) | None => 0,
			};
			if upload_ids.len() != files {
				bevybail!("a post with files is published once it is prepared");
			}
			let new = NewStatus {
				status: Self::text(&post).into_owned(),
				media_ids: upload_ids,
				visibility: MastodonStatus::PUBLIC,
				scheduled_at: match time {
					PublishTime::Now => None,
					PublishTime::At(at) => at.format_iso8601().xsome(),
				},
			};
			this.api
				.publish(&new, token.vendor_key())
				.await
				.map_err(|err| {
					Self::explain(err, SocialRefusal::Unknown("422".into()))
				})?
				.receipt()
		})
	}

	fn discard(&self, prepared: PreparedSocialPost) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			for id in &prepared.upload_ids {
				this.api.drop_media(id).await?;
			}
			OK
		})
	}

	fn status(&self, id: SocialPostId) -> Reply<SocialPostState> {
		let this = self.clone();
		Box::pin(async move {
			let Some(scheduled) = ScheduledId::read(&id) else {
				return this.api.status(&id).await?.state().xok();
			};
			match this.api.scheduled(&scheduled).await? {
				Some(status) => status.state(),
				// removed, refused as it came due or out under an id of its
				// own, and a server says which of nothing
				None => SocialPostState::Unknown(
					"scheduled no longer: if it went out it is in the list, \
					 under another id"
						.into(),
				)
				.xok(),
			}
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
		let this = self.clone();
		Box::pin(async move {
			let before = page.as_ref().map(PageCursor::as_str);
			let (statuses, next) = this.api.statuses(before).await?;
			Paged {
				items: statuses
					.into_iter()
					.filter_map(|status| status.entry().transpose())
					.collect::<Result<Vec<_>>>()?,
				next: next.map(PageCursor::new),
			}
			.xok()
		})
	}

	fn remove(&self, id: SocialPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			match ScheduledId::read(&id) {
				Some(scheduled) => this.api.unschedule(&scheduled).await,
				None => this.api.remove(&id).await,
			}
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn counts_as_a_server_does() {
		let link = CountedText::LINK;
		link.len().xpect_eq(23);
		for (text, expected) in [
			("Peas and beans", "Peas and beans"),
			("a\n\nb  c ", "a\n\nb  c "),
			// however long or short it is
			("https://a.example", link),
			(
				"See https://garden.example.com/open-day/2027?a=b#c.\nCome",
				&*format!("See {link}.\nCome"),
			),
			("(http://a.example)", &*format!("({link})")),
			// one without its scheme is words
			("garden.example.com", "garden.example.com"),
			("Hi @ann@social.example.org, and @bo", "Hi @ann, and @bo"),
			("(@ann@social.example.org)", "(@ann)"),
			("Ask @ann@social.example.org.", "Ask @ann."),
			("@ann@.", "@ann@."),
			// no mentions
			("ann@example.com", "ann@example.com"),
			("a@b@c", "a@b@c"),
			("@an.n@example.com", "@an.n@example.com"),
			("@@", "@@"),
			("@ann@", "@ann@"),
		] {
			CountedText::of(text).as_str().xpect_eq(expected);
		}
	}
}
