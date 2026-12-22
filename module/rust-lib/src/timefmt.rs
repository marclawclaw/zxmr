//! Moments as the person reads them, in the time zone they chose: the one formatter of the module.
//!
//! The setting is the config's `timeZone`: "" for the machine's own time zone (the default: the module and
//! the app run on the person's machine, so the module's local zone is theirs), `UTC`, or an IANA name such
//! as `Europe/Paris`. The zone database is bundled, so a name means the same on every machine and daylight
//! saving is the one of the date shown, not of today. Months are English whatever the locale.
//!
//! The setting is kept here as the process's one zone ([`apply`], called when the config is read and when
//! it is stored), so the next text asked uses it with no restart. Every text of a moment goes through
//! [`moment`] (`12 Jan 2027, 15:05 CET`) or [`numeric`] (`2027-01-12 15:05 CET`); the time of day is
//! [`clock`]. The zone is written as its abbreviation (`CET`), or as its offset (`+05:45`) when the zone
//! has no letters of its own.

use std::cell::RefCell;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use jiff::Timestamp;

/// A time zone setting, understood.
#[derive(Clone, Debug)]
pub enum Zone {
    /// The machine's own.
    Local,
    Utc,
    /// An IANA zone.
    Named(TimeZone),
}

/// What the zone is until the config says: the machine's own. (The unit tests of this crate start on
/// UTC, so no test depends on the zone of the machine that runs it; each test of a zone sets its own.)
const START: Zone = if cfg!(test) { Zone::Utc } else { Zone::Local };

static ZONE: RwLock<Zone> = RwLock::new(START);

thread_local! {
    static OVERRIDE: RefCell<Option<Zone>> = const { RefCell::new(None) };
}

/// How long the machine's zone, once read, is trusted: a person who travels is followed within the minute.
const LOCAL_FRESH: Duration = Duration::from_secs(60);
static LOCAL: Mutex<Option<(Instant, TimeZone)>> = Mutex::new(None);

fn system() -> TimeZone {
    let mut held = LOCAL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, tz)) = held.as_ref() {
        if at.elapsed() < LOCAL_FRESH {
            return tz.clone();
        }
    }
    let tz = TimeZone::system();
    *held = Some((Instant::now(), tz.clone()));
    tz
}

/// The setting `text`, understood: "" (or `local`) is the machine's zone, `UTC` is UTC, anything else an
/// IANA name. A name that is none is refused, in words that say what to type.
pub fn parse(text: &str) -> Result<Zone, String> {
    let t = text.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("local") {
        return Ok(Zone::Local);
    }
    if t.eq_ignore_ascii_case("utc") {
        return Ok(Zone::Utc);
    }
    match TimeZone::get(t) {
        Ok(tz) => Ok(Zone::Named(tz)),
        Err(_) => Err(format!(
            "Unknown time zone {t:?}: type an IANA name such as Europe/Paris or America/New_York, or UTC, or leave it as Local."
        )),
    }
}

/// The setting as it is stored: "" for local, `UTC`, or the IANA name as the database spells it; an error
/// for a name that is none.
pub fn canonical(text: &str) -> Result<String, String> {
    Ok(match parse(text)? {
        Zone::Local => String::new(),
        Zone::Utc => "UTC".to_owned(),
        Zone::Named(tz) => tz.iana_name().map_or_else(|| text.trim().to_owned(), str::to_owned),
    })
}

/// Use the setting `text` from now on. One that does not parse (a config written by hand) leaves the
/// machine's zone: the times never refuse to show. Whether to refuse it is `configure`'s ([`canonical`]).
pub fn apply(text: &str) {
    set(parse(text).unwrap_or(Zone::Local));
}

fn set(zone: Zone) {
    if cfg!(test) {
        // A unit test sets the zone of its own thread alone: tests run side by side, and none changes
        // another's.
        OVERRIDE.with(|o| *o.borrow_mut() = Some(zone));
    } else {
        *ZONE.write().unwrap_or_else(|e| e.into_inner()) = zone;
    }
}

/// Run `f` with the setting `text` for this thread alone, then put the thread's zone back. For tests: the
/// zone of one test does not reach another running beside it, and none depends on the machine's.
///
/// # Panics
/// If `text` is not a time zone.
pub fn with_zone<R>(text: &str, f: impl FnOnce() -> R) -> R {
    let zone = parse(text).expect("a time zone");
    let before = OVERRIDE.with(|o| o.borrow_mut().replace(zone));
    let out = f();
    OVERRIDE.with(|o| *o.borrow_mut() = before);
    out
}

fn current() -> Zone {
    OVERRIDE.with(|o| o.borrow().clone()).unwrap_or_else(|| ZONE.read().unwrap_or_else(|e| e.into_inner()).clone())
}

fn resolve(zone: &Zone) -> TimeZone {
    match zone {
        Zone::Local => system(),
        Zone::Utc => TimeZone::UTC,
        Zone::Named(tz) => tz.clone(),
    }
}

/// The machine's own zone, for the Settings page's "Local (Europe/Paris)": its IANA name, or its offset now
/// (`UTC+01:00`) when it has none.
pub fn local_name() -> String {
    let tz = system();
    match tz.iana_name() {
        Some(name) => name.to_owned(),
        None => format!("UTC{}", offset_text(tz.to_offset_info(Timestamp::now()).offset().seconds())),
    }
}

/// `+05:45`, `-03:30`, `+00:00`.
fn offset_text(seconds: i32) -> String {
    let sign = if seconds < 0 { '-' } else { '+' };
    let minutes = seconds.unsigned_abs() / 60;
    format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

struct Local {
    year: i16,
    month: i8,
    day: i8,
    hour: i8,
    minute: i8,
    /// `CET`, or `+05:45` for a zone with no letters of its own.
    zone: String,
}

/// `secs` since the epoch, on the wall of the zone now chosen.
fn local(secs: u64) -> Local {
    let ts = Timestamp::from_second(i64::try_from(secs).unwrap_or(i64::MAX)).unwrap_or(Timestamp::MAX);
    let tz = resolve(&current());
    let info = tz.to_offset_info(ts);
    let dt = info.offset().to_datetime(ts);
    let abbreviation = info.abbreviation();
    let lettered = abbreviation.len() >= 2 && abbreviation.bytes().all(|b| b.is_ascii_alphabetic());
    Local {
        year: dt.year(),
        month: dt.month(),
        day: dt.day(),
        hour: dt.hour(),
        minute: dt.minute(),
        zone: if lettered { abbreviation.to_owned() } else { offset_text(info.offset().seconds()) },
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A moment as the person reads it, in English whatever the locale: `12 Jan 2027, 15:05 CET`.
pub fn moment(secs: u64) -> String {
    let l = local(secs);
    format!(
        "{} {} {}, {:02}:{:02} {}",
        l.day,
        MONTHS[usize::try_from(l.month - 1).unwrap_or(0).min(11)],
        l.year,
        l.hour,
        l.minute,
        l.zone
    )
}

/// The same moment for a line that carries several, in the order of a date: `2027-01-12 15:05 CET`.
pub fn numeric(secs: u64) -> String {
    let l = local(secs);
    format!("{:04}-{:02}-{:02} {:02}:{:02} {}", l.year, l.month, l.day, l.hour, l.minute, l.zone)
}

/// The time of day of `ms` (since the epoch) on the wall of the zone now chosen, with the zone's name:
/// `14:32 CET`.
pub fn clock(ms: u64) -> String {
    let l = local(ms / 1000);
    format!("{:02}:{:02} {}", l.hour, l.minute, l.zone)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2027-01-12 14:05:00 UTC, a winter's day.
    const WINTER: u64 = 1_799_762_700;
    /// 2026-07-12 14:05:00 UTC, a summer's.
    const SUMMER: u64 = 1_783_865_100;

    #[test]
    fn utc_is_written_as_it_always_was() {
        with_zone("UTC", || {
            assert_eq!(moment(WINTER), "12 Jan 2027, 14:05 UTC");
            assert_eq!(numeric(WINTER), "2027-01-12 14:05 UTC");
            assert_eq!(moment(0), "1 Jan 1970, 00:00 UTC");
            assert_eq!(moment(1_709_164_800), "29 Feb 2024, 00:00 UTC");
            assert_eq!(moment(1_798_761_599), "31 Dec 2026, 23:59 UTC");
            assert_eq!(clock(1_700_000_000_000), "22:13 UTC");
        });
        // Whatever the case it is typed in.
        with_zone("utc", || assert_eq!(moment(WINTER), "12 Jan 2027, 14:05 UTC"));
    }

    #[test]
    fn paris_follows_daylight_saving_of_the_date_shown() {
        with_zone("Europe/Paris", || {
            assert_eq!(moment(WINTER), "12 Jan 2027, 15:05 CET");
            assert_eq!(moment(SUMMER), "12 Jul 2026, 16:05 CEST");
            assert_eq!(numeric(SUMMER), "2026-07-12 16:05 CEST");
            // The clocks go forward on 28 March 2027, 01:00 UTC: a minute either side.
            assert_eq!(moment(1_806_195_540), "28 Mar 2027, 01:59 CET");
            assert_eq!(moment(1_806_195_600), "28 Mar 2027, 03:00 CEST");
            assert_eq!(clock(WINTER * 1000), "15:05 CET");
        });
    }

    #[test]
    fn a_day_changes_with_the_zone() {
        with_zone("Pacific/Auckland", || assert_eq!(moment(1_798_761_599), "1 Jan 2027, 12:59 NZDT"));
        with_zone("America/Los_Angeles", || assert_eq!(moment(1_798_761_599), "31 Dec 2026, 15:59 PST"));
    }

    #[test]
    fn a_zone_without_letters_is_written_by_its_offset() {
        with_zone("Asia/Kathmandu", || assert_eq!(moment(WINTER), "12 Jan 2027, 19:50 +05:45"));
        with_zone("Asia/Kolkata", || assert_eq!(moment(WINTER), "12 Jan 2027, 19:35 IST"));
        with_zone("America/St_Johns", || assert_eq!(moment(WINTER), "12 Jan 2027, 10:35 NST"));
        assert_eq!(offset_text(5 * 3600 + 30 * 60), "+05:30");
        assert_eq!(offset_text(-(3 * 3600 + 30 * 60)), "-03:30");
        assert_eq!(offset_text(0), "+00:00");
    }

    #[test]
    fn an_unknown_zone_is_refused_in_words() {
        for bad in ["Mars/Olympus", "Europe/Pariss", "CET+1", "../etc/passwd"] {
            let e = parse(bad).unwrap_err();
            assert!(e.starts_with("Unknown time zone"), "{e}");
            assert!(e.contains("Europe/Paris"), "{e}");
            assert!(canonical(bad).is_err());
        }
    }

    #[test]
    fn the_setting_is_stored_in_one_spelling() {
        assert_eq!(canonical("").unwrap(), "");
        assert_eq!(canonical("  Local ").unwrap(), "");
        assert_eq!(canonical("utc").unwrap(), "UTC");
        assert_eq!(canonical(" Europe/Paris ").unwrap(), "Europe/Paris");
    }

    #[test]
    fn the_default_is_the_machines_own_zone() {
        assert!(matches!(parse("").unwrap(), Zone::Local));
        assert!(matches!(parse("local").unwrap(), Zone::Local));
        assert_eq!(crate::Config::default().time_zone, "");
        // The same moment, written by the machine's zone read on its own: the offset and letters agree.
        let tz = TimeZone::system();
        let ts = Timestamp::from_second(WINTER as i64).unwrap();
        let info = tz.to_offset_info(ts);
        let dt = info.offset().to_datetime(ts);
        with_zone("", || {
            let text = moment(WINTER);
            assert!(text.starts_with(&format!("{} ", dt.day())), "{text}");
            assert!(text.contains(&format!(", {:02}:{:02} ", dt.hour(), dt.minute())), "{text}");
        });
        assert!(!local_name().is_empty());
    }
}
