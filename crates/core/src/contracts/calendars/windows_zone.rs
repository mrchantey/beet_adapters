//! [`WindowsZone`], the time zones Outlook goes by.
use beet::prelude::*;

/// A time zone as Windows names it, ie `AUS Eastern Standard Time`, which is
/// how Microsoft Graph names those it takes
/// ([dateTimeTimeZone](https://learn.microsoft.com/en-us/graph/api/resources/datetimetimezone)),
/// and Outlook those of an invitation it sends.
pub struct WindowsZone;

impl WindowsZone {
	/// The place each Windows zone is named by, from CLDR's
	/// [windowsZones](https://github.com/unicode-org/cldr/blob/main/common/supplemental/windowsZones.xml),
	/// by its present name.
	const ZONES: &'static [(&'static str, &'static str)] = &[
		("Afghanistan Standard Time", "Asia/Kabul"),
		("Alaskan Standard Time", "America/Anchorage"),
		("Alberta Standard Time", "America/Edmonton"),
		("Aleutian Standard Time", "America/Adak"),
		("Altai Standard Time", "Asia/Barnaul"),
		("Arab Standard Time", "Asia/Riyadh"),
		("Arabian Standard Time", "Asia/Dubai"),
		("Arabic Standard Time", "Asia/Baghdad"),
		("Argentina Standard Time", "America/Argentina/Buenos_Aires"),
		("Astrakhan Standard Time", "Europe/Astrakhan"),
		("Atlantic Standard Time", "America/Halifax"),
		("AUS Central Standard Time", "Australia/Darwin"),
		("Aus Central W. Standard Time", "Australia/Eucla"),
		("AUS Eastern Standard Time", "Australia/Sydney"),
		("Azerbaijan Standard Time", "Asia/Baku"),
		("Azores Standard Time", "Atlantic/Azores"),
		("Bahia Standard Time", "America/Bahia"),
		("Bangladesh Standard Time", "Asia/Dhaka"),
		("Belarus Standard Time", "Europe/Minsk"),
		("Bougainville Standard Time", "Pacific/Bougainville"),
		("British Columbia Standard Time", "America/Vancouver"),
		("Canada Central Standard Time", "America/Regina"),
		("Cape Verde Standard Time", "Atlantic/Cape_Verde"),
		("Caucasus Standard Time", "Asia/Yerevan"),
		("Cen. Australia Standard Time", "Australia/Adelaide"),
		("Central America Standard Time", "America/Guatemala"),
		("Central Asia Standard Time", "Asia/Bishkek"),
		("Central Brazilian Standard Time", "America/Cuiaba"),
		("Central Europe Standard Time", "Europe/Budapest"),
		("Central European Standard Time", "Europe/Warsaw"),
		("Central Pacific Standard Time", "Pacific/Guadalcanal"),
		("Central Standard Time", "America/Chicago"),
		("Central Standard Time (Mexico)", "America/Mexico_City"),
		("Chatham Islands Standard Time", "Pacific/Chatham"),
		("China Standard Time", "Asia/Shanghai"),
		("Cuba Standard Time", "America/Havana"),
		("Dateline Standard Time", "Etc/GMT+12"),
		("E. Africa Standard Time", "Africa/Nairobi"),
		("E. Australia Standard Time", "Australia/Brisbane"),
		("E. Europe Standard Time", "Europe/Chisinau"),
		("E. South America Standard Time", "America/Sao_Paulo"),
		("Easter Island Standard Time", "Pacific/Easter"),
		("Eastern Standard Time", "America/New_York"),
		("Eastern Standard Time (Mexico)", "America/Cancun"),
		("Egypt Standard Time", "Africa/Cairo"),
		("Ekaterinburg Standard Time", "Asia/Yekaterinburg"),
		("Fiji Standard Time", "Pacific/Fiji"),
		("FLE Standard Time", "Europe/Kyiv"),
		("Georgian Standard Time", "Asia/Tbilisi"),
		("GMT Standard Time", "Europe/London"),
		("Greenland Standard Time", "America/Nuuk"),
		("Greenwich Standard Time", "Atlantic/Reykjavik"),
		("GTB Standard Time", "Europe/Bucharest"),
		("Haiti Standard Time", "America/Port-au-Prince"),
		("Hawaiian Standard Time", "Pacific/Honolulu"),
		("India Standard Time", "Asia/Kolkata"),
		("Iran Standard Time", "Asia/Tehran"),
		("Israel Standard Time", "Asia/Jerusalem"),
		("Jordan Standard Time", "Asia/Amman"),
		("Kaliningrad Standard Time", "Europe/Kaliningrad"),
		("Korea Standard Time", "Asia/Seoul"),
		("Libya Standard Time", "Africa/Tripoli"),
		("Line Islands Standard Time", "Pacific/Kiritimati"),
		("Lord Howe Standard Time", "Australia/Lord_Howe"),
		("Magadan Standard Time", "Asia/Magadan"),
		("Magallanes Standard Time", "America/Punta_Arenas"),
		("Manitoba Standard Time", "America/Winnipeg"),
		("Marquesas Standard Time", "Pacific/Marquesas"),
		("Mauritius Standard Time", "Indian/Mauritius"),
		("Middle East Standard Time", "Asia/Beirut"),
		("Montevideo Standard Time", "America/Montevideo"),
		("Morocco Standard Time", "Africa/Casablanca"),
		("Mountain Standard Time", "America/Denver"),
		("Mountain Standard Time (Mexico)", "America/Mazatlan"),
		("Myanmar Standard Time", "Asia/Yangon"),
		("N. Central Asia Standard Time", "Asia/Novosibirsk"),
		("Namibia Standard Time", "Africa/Windhoek"),
		("Nepal Standard Time", "Asia/Kathmandu"),
		("New Zealand Standard Time", "Pacific/Auckland"),
		("Newfoundland Standard Time", "America/St_Johns"),
		("Norfolk Standard Time", "Pacific/Norfolk"),
		("North Asia East Standard Time", "Asia/Irkutsk"),
		("North Asia Standard Time", "Asia/Krasnoyarsk"),
		("North Korea Standard Time", "Asia/Pyongyang"),
		("Omsk Standard Time", "Asia/Omsk"),
		("Pacific SA Standard Time", "America/Santiago"),
		("Pacific Standard Time", "America/Los_Angeles"),
		("Pacific Standard Time (Mexico)", "America/Tijuana"),
		("Pakistan Standard Time", "Asia/Karachi"),
		("Paraguay Standard Time", "America/Asuncion"),
		("Qyzylorda Standard Time", "Asia/Qyzylorda"),
		("Romance Standard Time", "Europe/Paris"),
		("Russia Time Zone 10", "Asia/Srednekolymsk"),
		("Russia Time Zone 11", "Asia/Kamchatka"),
		("Russia Time Zone 3", "Europe/Samara"),
		("Russian Standard Time", "Europe/Moscow"),
		("SA Eastern Standard Time", "America/Cayenne"),
		("SA Pacific Standard Time", "America/Bogota"),
		("SA Western Standard Time", "America/La_Paz"),
		("Saint Pierre Standard Time", "America/Miquelon"),
		("Sakhalin Standard Time", "Asia/Sakhalin"),
		("Samoa Standard Time", "Pacific/Apia"),
		("Sao Tome Standard Time", "Africa/Sao_Tome"),
		("Saratov Standard Time", "Europe/Saratov"),
		("SE Asia Standard Time", "Asia/Bangkok"),
		("Singapore Standard Time", "Asia/Singapore"),
		("South Africa Standard Time", "Africa/Johannesburg"),
		("South Sudan Standard Time", "Africa/Juba"),
		("Sri Lanka Standard Time", "Asia/Colombo"),
		("Sudan Standard Time", "Africa/Khartoum"),
		("Syria Standard Time", "Asia/Damascus"),
		("Taipei Standard Time", "Asia/Taipei"),
		("Tasmania Standard Time", "Australia/Hobart"),
		("Tocantins Standard Time", "America/Araguaina"),
		("Tokyo Standard Time", "Asia/Tokyo"),
		("Tomsk Standard Time", "Asia/Tomsk"),
		("Tonga Standard Time", "Pacific/Tongatapu"),
		("Transbaikal Standard Time", "Asia/Chita"),
		("Turkey Standard Time", "Europe/Istanbul"),
		("Turks And Caicos Standard Time", "America/Grand_Turk"),
		("Ulaanbaatar Standard Time", "Asia/Ulaanbaatar"),
		("US Eastern Standard Time", "America/Indiana/Indianapolis"),
		("US Mountain Standard Time", "America/Phoenix"),
		("UTC", "UTC"),
		("UTC+12", "Etc/GMT-12"),
		("UTC+13", "Etc/GMT-13"),
		("UTC-02", "Etc/GMT+2"),
		("UTC-08", "Etc/GMT+8"),
		("UTC-09", "Etc/GMT+9"),
		("UTC-11", "Etc/GMT+11"),
		("Venezuela Standard Time", "America/Caracas"),
		("Vladivostok Standard Time", "Asia/Vladivostok"),
		("Volgograd Standard Time", "Europe/Volgograd"),
		("W. Australia Standard Time", "Australia/Perth"),
		("W. Central Africa Standard Time", "Africa/Lagos"),
		("W. Europe Standard Time", "Europe/Berlin"),
		("W. Mongolia Standard Time", "Asia/Hovd"),
		("West Asia Standard Time", "Asia/Tashkent"),
		("West Bank Standard Time", "Asia/Hebron"),
		("West Pacific Standard Time", "Pacific/Port_Moresby"),
		("Yakutsk Standard Time", "Asia/Yakutsk"),
		("Yukon Standard Time", "America/Whitehorse"),
	];
	/// How Graph marks a zone of Windows' own in an event's original zones.
	const OWN: &'static str = "tzone://Microsoft/";

	/// The zone Microsoft calls `name`, by Windows or by IANA. `None` for one that
	/// was made by hand, which Graph names `tzone://Microsoft/Custom`.
	pub fn read(name: &str) -> Option<TimeZoneId> {
		let name = name.strip_prefix(Self::OWN).unwrap_or(name);
		let known = Self::ZONES
			.iter()
			.find(|(windows, _)| windows.eq_ignore_ascii_case(name))
			.map(|(_, zone)| *zone);
		TimeZoneId::parse(known.unwrap_or(name)).ok()
	}

	/// What Windows calls `zone`, else the zone whose clock reads the same for
	/// two years from `since`, ie `Eastern Standard Time` for
	/// `America/Toronto`,
	/// one of its own continent before any other.
	///
	/// # Errors
	/// Errors where no zone of Windows keeps its clock.
	pub fn write(zone: &TimeZoneId, since: Timestamp) -> Result<&'static str> {
		let name = zone.to_string();
		let named = Self::ZONES.iter().find(|(_, known)| *known == name);
		if let Some((windows, _)) = named {
			return Ok(windows);
		}
		let continent = name.split('/').next().unwrap_or_default();
		let is_near = |known: &str| known.split('/').next() == Some(continent);
		let mut alike = None;
		for (windows, known) in Self::ZONES {
			if (alike.is_some() && !is_near(known))
				|| !Self::is_alike(zone, &TimeZoneId::parse(known)?, since)?
			{
				continue;
			}
			alike = Some(*windows);
			if is_near(known) {
				break;
			}
		}
		alike.ok_or_else(|| {
			bevyhow!(
				"Outlook has no time zone that keeps the clock of `{zone}`: \
				 give the time in another, ie `UTC`"
			)
		})
	}

	/// Whether the clocks of both read alike, looked at each week.
	fn is_alike(
		zone: &TimeZoneId,
		other: &TimeZoneId,
		since: Timestamp,
	) -> Result<bool> {
		const WEEK: i64 = 7 * 24 * 60 * 60 * 1_000;
		for week in 0..104 {
			let instant = Timestamp::from_millis(since.millis() + week * WEEK);
			let read = |zone: &TimeZoneId| {
				ZonedTime::new(instant, zone.clone()).format_local()
			};
			if read(zone)? != read(other)? {
				return false.xok();
			}
		}
		true.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each zone there is may be written, and comes back as it was.
	#[beet::test]
	fn each_comes_back() {
		let since = Timestamp::from_secs(1_800_000_000);
		for (windows, zone) in WindowsZone::ZONES {
			let zone = TimeZoneId::parse(zone).unwrap();
			WindowsZone::read(windows).unwrap().xpect_eq(zone.clone());
			WindowsZone::write(&zone, since).unwrap().xpect_eq(*windows);
		}
	}

	#[beet::test]
	fn finds_a_zone_by_its_clock() {
		let since = Timestamp::from_secs(1_800_000_000);
		let write = |zone: &str| {
			WindowsZone::write(&TimeZoneId::parse(zone).unwrap(), since)
				.map_err(|err| err.to_string())
		};
		write("Australia/Melbourne")
			.unwrap()
			.xpect_eq("AUS Eastern Standard Time");
		write("America/Toronto")
			.unwrap()
			.xpect_eq("Eastern Standard Time");
		write("Africa/Algiers")
			.unwrap()
			.xpect_eq("W. Central Africa Standard Time");
		// two hours forward in summer, and nowhere else
		write("Antarctica/Troll")
			.unwrap_err()
			.xpect_contains("no time zone that keeps the clock");
		let read = |name: &str| WindowsZone::read(name);
		read("tzone://Microsoft/Utc")
			.unwrap()
			.xpect_eq(TimeZoneId::utc());
		read("Europe/Paris")
			.unwrap()
			.to_string()
			.as_str()
			.xpect_eq("Europe/Paris");
		read("tzone://Microsoft/Custom").xpect_none();
	}
}
