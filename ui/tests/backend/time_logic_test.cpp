// The time zone the backend words times in (src/time_logic.*): UTC, an IANA name with the daylight saving of the
// date shown, the machine's own by default, and a name that is no zone. Every test sets its zone; none
// depends on the machine's (the machine's own is set through TZ).
#include <QLocale>
#include <QtTest>

#include <stdlib.h>
#include <time.h>

#include "time_logic.h"

using namespace zxmrtime;

namespace {
// 2027-01-12 14:05:00 UTC, a winter's day, and 2026-07-12 14:05:00 UTC, a summer's.
constexpr qint64 kWinter = 1799762700;
constexpr qint64 kSummer = 1783865100;
}  // namespace

class TimeTest : public QObject {
    Q_OBJECT
private slots:
    void cleanup() { setZone(QString()); }

    void utc_is_written_as_it_always_was() {
        setZone(QStringLiteral("UTC"));
        QCOMPARE(moment(kWinter), QStringLiteral("12 Jan 2027, 14:05 UTC"));
        QCOMPARE(moment(0), QStringLiteral("1 Jan 1970, 00:00 UTC"));
        QCOMPARE(moment(1709164800), QStringLiteral("29 Feb 2024, 00:00 UTC"));
        QCOMPARE(moment(1798761599), QStringLiteral("31 Dec 2026, 23:59 UTC"));
        // Whatever the case it is typed in.
        setZone(QStringLiteral(" utc "));
        QCOMPARE(moment(kWinter), QStringLiteral("12 Jan 2027, 14:05 UTC"));
    }

    void paris_follows_the_daylight_saving_of_the_date_shown() {
        setZone(QStringLiteral("Europe/Paris"));
        QCOMPARE(moment(kWinter), QStringLiteral("12 Jan 2027, 15:05 CET"));
        QCOMPARE(moment(kSummer), QStringLiteral("12 Jul 2026, 16:05 CEST"));
        // The clocks go forward on 28 March 2027, 01:00 UTC: a minute either side.
        QCOMPARE(moment(1806195540), QStringLiteral("28 Mar 2027, 01:59 CET"));
        QCOMPARE(moment(1806195600), QStringLiteral("28 Mar 2027, 03:00 CEST"));
    }

    void a_zone_with_no_letters_of_its_own_is_written_by_its_offset() {
        setZone(QStringLiteral("Asia/Kathmandu"));
        QCOMPARE(moment(kWinter), QStringLiteral("12 Jan 2027, 19:50 +05:45"));
        setZone(QStringLiteral("Asia/Kolkata"));
        QCOMPARE(moment(kWinter), QStringLiteral("12 Jan 2027, 19:35 IST"));
        setZone(QStringLiteral("America/St_Johns"));
        QCOMPARE(moment(kWinter), QStringLiteral("12 Jan 2027, 10:35 NST"));
    }

    void the_month_is_english_whatever_the_locale() {
        QLocale::setDefault(QLocale(QLocale::German, QLocale::Germany));
        setZone(QStringLiteral("Europe/Paris"));
        QCOMPARE(moment(1798761599), QStringLiteral("1 Jan 2027, 00:59 CET"));
        QCOMPARE(moment(kSummer), QStringLiteral("12 Jul 2026, 16:05 CEST"));
        QLocale::setDefault(QLocale(QLocale::C));
    }

    void the_default_is_the_machines_own_zone() {
        const QByteArray was = qgetenv("TZ");
        for (const char *machine : {"Europe/Paris", "Pacific/Auckland", "UTC"}) {
            qputenv("TZ", machine);
            tzset();
            setZone(QString());
            QCOMPARE(zone(), QString());
            const QString local = moment(kWinter);
            setZone(QString::fromLatin1(machine));
            // The machine's zone and the same zone named are one and the same.
            QCOMPARE(local, moment(kWinter));
            setZone(QStringLiteral("local"));
            QCOMPARE(moment(kWinter), local);
        }
        if (was.isEmpty()) qunsetenv("TZ"); else qputenv("TZ", was);
        tzset();
    }

    void a_name_that_is_no_zone_leaves_the_machines_zone_and_the_time_shows() {
        qputenv("TZ", "Europe/Paris");
        tzset();
        setZone(QStringLiteral("Mars/Olympus"));
        QCOMPARE(zone(), QStringLiteral("Mars/Olympus"));
        QCOMPARE(moment(kWinter), QStringLiteral("12 Jan 2027, 15:05 CET"));
        qunsetenv("TZ");
        tzset();
    }

    void a_change_of_zone_shows_in_the_next_text() {
        setZone(QStringLiteral("UTC"));
        QCOMPARE(moment(kWinter), QStringLiteral("12 Jan 2027, 14:05 UTC"));
        setZone(QStringLiteral("Europe/Paris"));
        QCOMPARE(moment(kWinter), QStringLiteral("12 Jan 2027, 15:05 CET"));
    }
};

QTEST_GUILESS_MAIN(TimeTest)
#include "time_logic_test.moc"
