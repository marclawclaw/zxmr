#pragma once

#include <QString>

// Moments as the person reads them, in the time zone chosen in zXMR's Settings: the one helper of the
// backend (zxmr_module's timefmt.rs is the module's), with Qt Core alone: tests/backend/time_logic_test.cpp.
//
// The setting is zxmr_module's config `timeZone`: "" for the machine's own time zone (the default; the app
// and the module run on the same machine), "UTC", or an IANA name such as "Europe/Paris". The backend reads
// it from the module's config (get_config) before it words a time and hands it to setZone, so a change in
// Settings shows in the next text, with no restart. Months are English whatever the locale; daylight saving
// is the one of the date shown.
namespace zxmrtime {

// Use this setting from now on. A name that is no zone leaves the machine's own: the times always show
// (the module refuses such a name when it is saved).
void setZone(const QString &setting);

// The setting in use, as it was given.
QString zone();

// `secs` since the epoch as "12 Jan 2027, 15:05 CET": the zone's abbreviation, or its offset ("+05:45") when
// it has none of its own.
QString moment(qint64 secs);

}  // namespace zxmrtime
