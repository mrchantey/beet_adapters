//! [`ClientZone`], whose wall clock a client's times are read by.
use beet::prelude::*;

/// The IANA zone a client's `TimeZone` means, every time of a client's being
/// told by its own wall clock.
///
/// Campaign Monitor names a zone as Windows shows one, ie
/// `(GMT+10:00) Canberra, Melbourne, Sydney`, and has renamed some, so a zone
/// is found by any one place of its name. The offset beside it is the
/// standard one alone, and some are out of date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClientZone(TimeZoneId);

impl ClientZone {
	/// The places no IANA zone is named after.
	const PLACES: [(&'static str, &'static str); 37] = [
		("Coordinated Universal Time", "UTC"),
		("Coordinated Universal Time+12", "Etc/GMT-12"),
		("Coordinated Universal Time-02", "Etc/GMT+2"),
		("Coordinated Universal Time-11", "Etc/GMT+11"),
		("International Date Line West", "Etc/GMT+12"),
		("Mid-Atlantic", "Etc/GMT+2"),
		("West Central Africa", "Africa/Lagos"),
		("Port Louis", "Indian/Mauritius"),
		("Ekaterinburg", "Asia/Yekaterinburg"),
		("Islamabad", "Asia/Karachi"),
		("Chennai", "Asia/Kolkata"),
		("Sri Jayawardenepura", "Asia/Colombo"),
		("Astana", "Asia/Almaty"),
		("Yangon (Rangoon)", "Asia/Yangon"),
		("Beijing", "Asia/Shanghai"),
		("Osaka", "Asia/Tokyo"),
		("Canberra", "Australia/Sydney"),
		("Petropavlovsk-Kamchatsky - Old", "Asia/Kamchatka"),
		("Nuku'alofa", "Pacific/Tongatapu"),
		("Samoa", "Pacific/Apia"),
		("Cape Verde Is.", "Atlantic/Cape_Verde"),
		("Brasilia", "America/Sao_Paulo"),
		("Greenland", "America/Nuuk"),
		("Newfoundland", "America/St_Johns"),
		("Georgetown", "America/Guyana"),
		("Atlantic Time (Canada)", "America/Halifax"),
		("Eastern Time (US & Canada)", "America/New_York"),
		("Indiana (East)", "America/Indiana/Indianapolis"),
		("Central America", "America/Guatemala"),
		("Central Time (US & Canada)", "America/Chicago"),
		("Saskatchewan", "America/Regina"),
		("Mountain Time (US & Canada)", "America/Denver"),
		("Arizona", "America/Phoenix"),
		("Pacific Time (US & Canada)", "America/Los_Angeles"),
		("Baja California", "America/Tijuana"),
		("Alaska", "America/Anchorage"),
		("Hawaii", "Pacific/Honolulu"),
	];

	/// Where the rest are, ie `Europe/London`.
	const REGIONS: [&'static str; 8] = [
		"Europe",
		"Australia",
		"Asia",
		"Africa",
		"America",
		"Pacific",
		"Atlantic",
		"Indian",
	];

	/// `None` for a name no place of which is known.
	pub fn read(name: &str) -> Option<Self> {
		// ie `(GMT) Greenwich Mean Time : Dublin, Lisbon`
		let places = name.split_once(") ").map_or(name, |(_, places)| places);
		let places = places
			.split_once(" : ")
			.map_or(places, |(_, places)| places);
		places
			.split(", ")
			.map(str::trim)
			.filter(|place| !place.is_empty())
			.find_map(|place| {
				let named = Self::PLACES
					.iter()
					.find(|(held, _)| *held == place)
					.and_then(|(_, zone)| TimeZoneId::parse(zone).ok());
				named.or_else(|| {
					let place = place.replace(' ', "_");
					Self::REGIONS.iter().find_map(|region| {
						TimeZoneId::parse(&format!("{region}/{place}")).ok()
					})
				})
			})
			.map(Self)
	}

	/// The instant this wall clock reads `local`, ie `2021-10-25 10:28:00`.
	pub fn time(&self, local: &str) -> Result<Timestamp> {
		ZonedTime::from_local(&local.replacen(' ', "T", 1), self.0.clone())?
			.at
			.xok()
	}

	/// The day it reads at `time`.
	pub fn date(&self, time: Timestamp) -> Result<Date> {
		ZonedTime::new(time, self.0.clone()).date()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn zone(name: &str) -> SmolStr {
		ClientZone::read(name).unwrap().0.as_str().into()
	}

	/// Every name of its own wrapper's
	/// [list](https://github.com/campaignmonitor/createsend-ruby/blob/master/test/fixtures/timezones.json),
	/// each a zone, and where its rules have not changed since, one that far
	/// from UTC in January or in July.
	#[beet::test]
	fn knows_every_zone_offered() {
		// their clocks moved by law since it was written
		const MOVED: [&str; 21] = [
			"Casablanca",
			"Minsk",
			"Asuncion",
			"Istanbul",
			"Amman",
			"Damascus",
			"Windhoek",
			"Almaty",
			"Apia",
			"Caracas",
			"Magadan",
			"Nuuk",
			"Chihuahua",
			"Karachi",
			"Tehran",
			"Novosibirsk",
			"Krasnoyarsk",
			"Yakutsk",
			"Volgograd",
			"Kamchatka",
			"Fortaleza",
		];
		let is_as_named = |name: &str| {
			let zone = ClientZone::read(name)?.0;
			let offset = match name[4..].split_once(')')?.0 {
				"" => "+00:00",
				offset => offset,
			};
			let is_moved =
				MOVED.iter().any(|moved| zone.as_str().ends_with(moved));
			let is_so_far = ["2026-01-15T00:00:00Z", "2026-07-15T00:00:00Z"]
				.into_iter()
				.filter_map(Timestamp::parse_iso8601)
				.any(|time| {
					ZonedTime::new(time, zone.clone())
						.format_rfc3339()
						.is_ok_and(|local| local.ends_with(offset))
				});
			(is_moved || is_so_far).xsome()
		};
		NAMES
			.lines()
			.filter(|name| !name.is_empty())
			.filter(|name| is_as_named(name) != Some(true))
			.collect::<Vec<_>>()
			.xpect_eq(Vec::<&str>::new());
	}

	#[beet::test]
	fn reads_either_spelling() {
		zone("(GMT) Dublin, Edinburgh, Lisbon, London")
			.xpect_eq("Europe/Dublin");
		zone("(GMT) Greenwich Mean Time : Dublin, Edinburgh, Lisbon, London")
			.xpect_eq("Europe/Dublin");
		ClientZone::read("(GMT+10:00) Nowhere").xpect_none();
		ClientZone::read("").xpect_none();
	}

	/// By the wall clock, summer time and all.
	#[beet::test]
	fn reads_a_wall_clock() {
		let sydney =
			ClientZone::read("(GMT+10:00) Canberra, Melbourne, Sydney")
				.unwrap();
		let read =
			|local: &str| sydney.time(local).unwrap().format_iso8601_secs();
		read("2021-10-25 10:28:00").xpect_eq("2021-10-24T23:28:00Z");
		read("2021-06-25 10:28:00").xpect_eq("2021-06-25T00:28:00Z");
		sydney.time("yesterday").xpect_err();
		let time = Timestamp::parse_iso8601("2021-10-24T23:28:00Z").unwrap();
		sydney
			.date(time)
			.unwrap()
			.to_string()
			.xpect_eq("2021-10-25");
	}

	const NAMES: &str = r#"
(GMT) Casablanca
(GMT) Coordinated Universal Time
(GMT) Greenwich Mean Time : Dublin, Edinburgh, Lisbon, London
(GMT) Monrovia, Reykjavik
(GMT+01:00) Amsterdam, Berlin, Bern, Rome, Stockholm, Vienna
(GMT+01:00) Belgrade, Bratislava, Budapest, Ljubljana, Prague
(GMT+01:00) Brussels, Copenhagen, Madrid, Paris
(GMT+01:00) Sarajevo, Skopje, Warsaw, Zagreb
(GMT+01:00) West Central Africa
(GMT+02:00) Amman
(GMT+02:00) Athens, Bucharest, Istanbul
(GMT+02:00) Beirut
(GMT+02:00) Cairo
(GMT+02:00) Damascus
(GMT+02:00) Harare, Pretoria
(GMT+02:00) Helsinki, Kyiv, Riga, Sofia, Tallinn, Vilnius
(GMT+02:00) Jerusalem
(GMT+02:00) Minsk
(GMT+02:00) Windhoek
(GMT+03:00) Baghdad
(GMT+03:00) Kuwait, Riyadh
(GMT+03:00) Moscow, St. Petersburg, Volgograd
(GMT+03:00) Nairobi
(GMT+03:30) Tehran
(GMT+04:00) Abu Dhabi, Muscat
(GMT+04:00) Baku
(GMT+04:00) Port Louis
(GMT+04:00) Tbilisi
(GMT+04:00) Yerevan
(GMT+04:30) Kabul
(GMT+05:00) Ekaterinburg
(GMT+05:00) Islamabad, Karachi
(GMT+05:00) Tashkent
(GMT+05:30) Chennai, Kolkata, Mumbai, New Delhi
(GMT+05:30) Sri Jayawardenepura
(GMT+05:45) Kathmandu
(GMT+06:00) Astana
(GMT+06:00) Dhaka
(GMT+06:00) Novosibirsk
(GMT+06:30) Yangon (Rangoon)
(GMT+07:00) Bangkok, Hanoi, Jakarta
(GMT+07:00) Krasnoyarsk
(GMT+08:00) Beijing, Chongqing, Hong Kong, Urumqi
(GMT+08:00) Irkutsk
(GMT+08:00) Kuala Lumpur, Singapore
(GMT+08:00) Perth
(GMT+08:00) Taipei
(GMT+08:00) Ulaanbaatar
(GMT+09:00) Osaka, Sapporo, Tokyo
(GMT+09:00) Seoul
(GMT+09:00) Yakutsk
(GMT+09:30) Adelaide
(GMT+09:30) Darwin
(GMT+10:00) Brisbane
(GMT+10:00) Canberra, Melbourne, Sydney
(GMT+10:00) Guam, Port Moresby
(GMT+10:00) Hobart
(GMT+10:00) Vladivostok
(GMT+11:00) Magadan, Solomon Is., New Caledonia
(GMT+12:00) Auckland, Wellington
(GMT+12:00) Coordinated Universal Time+12
(GMT+12:00) Fiji
(GMT+12:00) Petropavlovsk-Kamchatsky - Old
(GMT+13:00) Nuku'alofa
(GMT-01:00) Azores
(GMT-01:00) Cape Verde Is.
(GMT-02:00) Coordinated Universal Time-02
(GMT-02:00) Mid-Atlantic
(GMT-03:00) Brasilia
(GMT-03:00) Buenos Aires
(GMT-03:00) Cayenne, Fortaleza
(GMT-03:00) Greenland
(GMT-03:00) Montevideo
(GMT-03:30) Newfoundland
(GMT-04:00) Asuncion
(GMT-04:00) Atlantic Time (Canada)
(GMT-04:00) Cuiaba
(GMT-04:00) Georgetown, La Paz, Manaus, San Juan
(GMT-04:00) Santiago
(GMT-04:30) Caracas
(GMT-05:00) Bogota, Lima, Quito
(GMT-05:00) Eastern Time (US & Canada)
(GMT-05:00) Indiana (East)
(GMT-06:00) Central America
(GMT-06:00) Central Time (US & Canada)
(GMT-06:00) Guadalajara, Mexico City, Monterrey
(GMT-06:00) Saskatchewan
(GMT-07:00) Arizona
(GMT-07:00) Chihuahua, La Paz, Mazatlan
(GMT-07:00) Mountain Time (US & Canada)
(GMT-08:00) Baja California
(GMT-08:00) Pacific Time (US & Canada)
(GMT-09:00) Alaska
(GMT-10:00) Hawaii
(GMT-11:00) Coordinated Universal Time-11
(GMT-11:00) Samoa
(GMT-12:00) International Date Line West
"#;
}
