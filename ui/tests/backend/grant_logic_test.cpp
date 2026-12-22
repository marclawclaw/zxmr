// What zxmr_ui asks the Monero wallet app when the operator grants its node access to the reserve
// wallet (monero.wallet.automate), and what each answer is taken to mean (src/grant_logic.*).
#include <QJsonArray>
#include <QLocale>
#include <QtTest>

#include <stdlib.h>
#include <time.h>

#include "grant_logic.h"
#include "time_logic.h"

using namespace zxmrgrant;

namespace {
QJsonObject statusWith(const QString &wallet, const QString &scope, bool open = true, const QString &module = QStringLiteral("zxmr_module"))
{
    return QJsonObject{{"ok", true},
                       {"grants", QJsonArray{QJsonObject{{"wallet", wallet}, {"module", module}, {"scope", scope}, {"open", open}, {"hot", true}}}}};
}
// 2027-01-12 14:05:00 UTC.
constexpr double kEnd = 1799762700;
QJsonObject statusEnding(const QString &wallet, const QJsonValue &end)
{
    QJsonObject g{{"wallet", wallet}, {"module", "zxmr_module"}, {"scope", "duties"}, {"open", true}, {"hot", true}};
    if (!end.isUndefined()) g.insert("expiresAt", end);
    return QJsonObject{{"ok", true}, {"grants", QJsonArray{g}}};
}
QJsonObject endedGrant(const QString &wallet, double end, const QString &module = QStringLiteral("zxmr_module"))
{
    return QJsonObject{{"wallet", wallet}, {"module", module}, {"scope", "duties"}, {"grantedAt", 1}, {"expiresAt", end}};
}
const QJsonObject kNone{{"ok", true}, {"grants", QJsonArray()}};
QJsonObject answered(const QString &wallet, const QString &scope = QStringLiteral("duties"))
{
    return QJsonObject{{"wallet", wallet}, {"module", "zxmr_module"}, {"scope", scope}, {"network", "regtest"}};
}
}  // namespace

class GrantTest : public QObject {
    Q_OBJECT
private slots:
    // The zone is the setting's: UTC here, whatever the machine's.
    void init() { zxmrtime::setZone(QStringLiteral("UTC")); }
    void cleanup() { zxmrtime::setZone(QString()); }

    void the_request_is_filled_in_whole() {
        const QJsonObject r = request(QStringLiteral("reserve"));
        QCOMPARE(r.value("wallet").toString(), QStringLiteral("reserve"));
        QCOMPARE(r.value("module").toString(), QStringLiteral("zxmr_module"));
        QCOMPARE(r.value("scope").toString(), QStringLiteral("duties"));
        const QString purpose = r.value("purpose").toString();
        QVERIFY(!purpose.isEmpty());
        // The wallet app's rule: one line, at most 256 characters, no control or invisible formatting character.
        QVERIFY(purpose.size() <= 256);
        for (const QChar c : purpose) {
            QVERIFY(!c.isNonCharacter());
            QVERIFY(c.category() != QChar::Other_Control && c.category() != QChar::Other_Format);
            QVERIFY(c != QLatin1Char('\n') && c != QLatin1Char('\r') && c != QChar(0x2028) && c != QChar(0x2029));
        }
        // The module's duties send no Monero: the scope asked for never lets it.
        QVERIFY(r.value("scope").toString() != QStringLiteral("duties+payouts"));
        QCOMPARE(r.keys().size(), 4);
    }

    void asking_waits_on_the_person() {
        const QJsonObject a = asking(QStringLiteral("reserve"));
        QCOMPARE(a.value("state").toString(), QStringLiteral("asking"));
        QCOMPARE(a.value("canAsk").toBool(), false);
        QCOMPARE(a.value("scope").toString(), QStringLiteral("duties"));
    }

    void allowed_is_counted_only_when_the_status_shows_it() {
        const QJsonObject o = outcome("reserve", true, answered("reserve"), {}, true, statusWith("reserve", "duties"));
        QCOMPARE(o.value("state").toString(), QStringLiteral("granted"));
        QVERIFY(o.value("text").toString().contains(QStringLiteral("Your node may use reserve")));
        QVERIFY(o.value("text").toString().contains(QStringLiteral("hot wallet")));
        QCOMPARE(o.value("shown").toObject().value("scope").toString(), QStringLiteral("duties"));
        // Said ok, status shows nothing: not granted as far as the app knows.
        const QJsonObject n = outcome("reserve", true, answered("reserve"), {}, true, kNone);
        QCOMPARE(n.value("state").toString(), QStringLiteral("unconfirmed"));
        QCOMPARE(n.value("canAsk").toBool(), true);
        QVERIFY(n.value("text").toString().contains(QStringLiteral("does not show")));
        // Status unreadable: not counted, and not asked again before it is read.
        const QJsonObject u = outcome("reserve", true, answered("reserve"), {}, false, {});
        QCOMPARE(u.value("state").toString(), QStringLiteral("unconfirmed"));
        QCOMPARE(u.value("canAsk").toBool(), false);
        // A grant to another module or another wallet is not this one.
        QCOMPARE(outcome("reserve", true, answered("reserve"), {}, true, statusWith("reserve", "duties", true, "other_module")).value("state").toString(),
                 QStringLiteral("unconfirmed"));
        QCOMPARE(outcome("reserve", true, answered("reserve"), {}, true, statusWith("other", "duties")).value("state").toString(), QStringLiteral("unconfirmed"));
        // An answer that names another wallet is not what was asked.
        QCOMPARE(outcome("reserve", true, answered("other"), {}, true, statusWith("reserve", "duties")).value("state").toString(), QStringLiteral("unconfirmed"));
    }

    void the_status_is_what_is_said_not_what_was_asked() {
        const QJsonObject o = outcome("reserve", true, answered("reserve"), {}, true, statusWith("reserve", "duties+payouts"));
        QCOMPARE(o.value("state").toString(), QStringLiteral("granted"));
        QVERIFY(o.value("text").toString().contains(QStringLiteral("send the payouts it builds")));
        QVERIFY(o.value("text").toString().contains(QStringLiteral("not the duties asked for")));
        const QJsonObject closed = outcome("reserve", true, answered("reserve"), {}, true, statusWith("reserve", "duties", false));
        QVERIFY(closed.value("text").toString().contains(QStringLiteral("only while the wallet is open")));
    }

    void declined_says_what_that_leaves() {
        const QJsonObject o = outcome("reserve", false, {}, "cancelled", true, kNone);
        QCOMPARE(o.value("state").toString(), QStringLiteral("declined"));
        QVERIFY(o.value("text").toString().contains(QStringLiteral("no access")));
        QCOMPARE(o.value("canAsk").toBool(), true);
        const QJsonObject had = outcome("reserve", false, {}, "cancelled", true, statusWith("reserve", "duties"));
        QVERIFY(had.value("text").toString().contains(QStringLiteral("already had")));
        // Declined and the status unreadable: nothing is claimed either way.
        const QJsonObject blind = outcome("reserve", false, {}, "cancelled", false, {});
        QCOMPARE(blind.value("state").toString(), QStringLiteral("declined"));
        QVERIFY(!blind.value("text").toString().contains(QStringLiteral("already had")));
        QVERIFY(!blind.value("text").toString().contains(QStringLiteral("no access")));
        QVERIFY(blind.value("text").toString().contains(QStringLiteral("is not known")));
    }

    void a_refusal_grants_nothing() {
        const QJsonObject o = outcome("reserve", false, {}, "bad_request", true, kNone);
        QCOMPARE(o.value("state").toString(), QStringLiteral("refused"));
        QVERIFY(o.value("text").toString().contains(QStringLiteral("Nothing was granted")));
    }

    void failed_reads_the_status_before_asking_again() {
        // A grant went through anyway: shown, with what the app said.
        const QJsonObject went = outcome("reserve", false, {}, "failed", true, statusWith("reserve", "duties"));
        QCOMPARE(went.value("state").toString(), QStringLiteral("granted"));
        QVERIFY(went.value("text").toString().contains(QStringLiteral("reported a failure")));
        QVERIFY(went.value("text").toString().contains(QStringLiteral("shows the access")));
        // Status read, no grant: said so, and asking again is open.
        const QJsonObject none = outcome("reserve", false, {}, "failed", true, kNone);
        QCOMPARE(none.value("state").toString(), QStringLiteral("failed"));
        QCOMPARE(none.value("checked").toBool(), true);
        QCOMPARE(none.value("canAsk").toBool(), true);
        QVERIFY(none.value("text").toString().contains(QStringLiteral("nothing was granted")));
        // Status not readable: asking again is shut until it is read.
        const QJsonObject blind = outcome("reserve", false, {}, "failed", false, {});
        QCOMPARE(blind.value("state").toString(), QStringLiteral("failed"));
        QCOMPARE(blind.value("checked").toBool(), false);
        QCOMPARE(blind.value("canAsk").toBool(), false);
        QVERIFY(blind.value("text").toString().contains(QStringLiteral("not known")));
        // A status that says it is not ok is not read.
        const QJsonObject refused = outcome("reserve", false, {}, "failed", true, QJsonObject{{"ok", false}, {"error", "no automation"}});
        QCOMPARE(refused.value("canAsk").toBool(), false);
    }

    // A grant is tied to the wallet's address: one made for another wallet under the name, or before grants carried an
    // address, is dropped by the wallet app, and the person is told why and asked to allow it again.
    void a_grant_the_wallet_app_dropped_says_why_and_can_be_asked_again() {
        const QJsonObject dropped{{"ok", true},
                                  {"grants", QJsonArray()},
                                  {"dropped", QJsonArray{QJsonObject{{"wallet", "reserve"}, {"module", "zxmr_module"}, {"scope", "duties"},
                                                                     {"why", "it was made for a different address than the wallet now named reserve"}}}}};
        const QJsonObject c = checked(QStringLiteral("reserve"), true, dropped);
        QCOMPARE(c.value("state").toString(), QStringLiteral("failed"));
        const QString text = c.value("text").toString();
        QVERIFY2(text.contains("taken away by the wallet app: it was made for a different address"), qPrintable(text));
        QVERIFY(text.contains("Allow it again here"));
        QVERIFY(c.value("canAsk").toBool());
        // After a declined re-ask the same is said; another wallet's drop is not.
        const QJsonObject d = outcome(QStringLiteral("reserve"), false, {}, QStringLiteral("cancelled"), true, dropped);
        QVERIFY(d.value("text").toString().contains("taken away by the wallet app"));
        QVERIFY(!checked(QStringLiteral("other"), true, dropped).value("text").toString().contains("taken away"));
    }

    // A revoke the wallet app has not saved is still in force and returns with the next start.
    void a_revoke_that_is_not_saved_is_said() {
        const QJsonObject unsaved{{"ok", true},
                                  {"grants", QJsonArray()},
                                  {"unsaved", QJsonArray{QJsonObject{{"wallet", "reserve"}, {"module", "zxmr_module"}, {"hot", true}, {"open", true}}}}};
        const QString text = checked(QStringLiteral("reserve"), true, unsaved).value("text").toString();
        QVERIFY2(text.contains("not saved yet: the access is still in force"), qPrintable(text));
    }

    void a_wallet_app_that_does_not_answer_the_intent_offers_the_manual_path() {
        for (const char *e : {"not_declared", "unavailable"}) {
            const QJsonObject o = outcome("reserve", false, {}, QString::fromLatin1(e), true, kNone);
            QCOMPARE(o.value("state").toString(), QStringLiteral("failed"));
            QCOMPARE(o.value("fallback").toBool(), true);
        }
        QCOMPARE(outcome("reserve", false, {}, "failed", true, kNone).value("fallback").toBool(), false);
        QVERIFY(outcome("reserve", false, {}, "not_declared", true, kNone).value("text").toString().contains(QStringLiteral("zxmr-intents-automate")));
    }

    void checking_again_follows_the_status() {
        QCOMPARE(checked("reserve", true, statusWith("reserve", "duties")).value("state").toString(), QStringLiteral("granted"));
        const QJsonObject none = checked("reserve", true, kNone);
        QCOMPARE(none.value("state").toString(), QStringLiteral("failed"));
        QCOMPARE(none.value("canAsk").toBool(), true);
        QCOMPARE(checked("reserve", false, {}).value("canAsk").toBool(), false);
    }

    // The wallet app's answer to a renewal adds `expiresAt` (a number, or null); what is said is the status's.
    void a_grant_says_until_when_as_the_status_shows_it() {
        const QJsonObject answer = [] { QJsonObject a = answered("reserve"); a.insert("expiresAt", kEnd); return a; }();
        const QJsonObject o = outcome("reserve", true, answer, {}, true, statusEnding("reserve", kEnd));
        QCOMPARE(o.value("state").toString(), QStringLiteral("granted"));
        const QString text = o.value("text").toString();
        QVERIFY2(text.contains("It lasts until 12 Jan 2027, 14:05 UTC."), qPrintable(text));
        QVERIFY(!text.contains("no end date"));
        QCOMPARE(o.value("shown").toObject().value("expiresAt").toDouble(), kEnd);

        // No end: the answer says null, or nothing (an older wallet app), and the status has none.
        for (const QJsonValue &end : {QJsonValue(QJsonValue::Null), QJsonValue(QJsonValue::Undefined)}) {
            QJsonObject a = answered("reserve");
            if (!end.isUndefined()) a.insert("expiresAt", end);
            const QJsonObject n = outcome("reserve", true, a, {}, true, statusEnding("reserve", end));
            QCOMPARE(n.value("state").toString(), QStringLiteral("granted"));
            QVERIFY(n.value("text").toString().contains("It has no end date."));
            QVERIFY(!n.value("text").toString().contains("lasts until"));
            QVERIFY(n.value("shown").toObject().value("expiresAt").isNull());
        }

        // The status decides: an answer that names another end is not what is said.
        QJsonObject other = answered("reserve");
        other.insert("expiresAt", kEnd + 86400);
        QVERIFY(outcome("reserve", true, other, {}, true, statusEnding("reserve", kEnd)).value("text").toString().contains("until 12 Jan 2027, 14:05 UTC"));
        // After a failure the status shows the access, with its end.
        QVERIFY(outcome("reserve", false, {}, "failed", true, statusEnding("reserve", kEnd)).value("text").toString().contains("until 12 Jan 2027, 14:05 UTC"));
        QVERIFY(checked("reserve", true, statusEnding("reserve", kEnd)).value("text").toString().contains("until 12 Jan 2027, 14:05 UTC"));
    }

    // The date is in the zone of Settings and in English, whatever the machine's time zone and language.
    void the_date_follows_the_setting_and_not_the_machine_or_the_locale() {
        const QByteArray was = qgetenv("TZ");
        QLocale::setDefault(QLocale(QLocale::German, QLocale::Germany));
        for (const char *machine : {"Pacific/Auckland", "America/Los_Angeles", "UTC"}) {
            qputenv("TZ", machine);
            tzset();
            zxmrtime::setZone(QStringLiteral("UTC"));
            QVERIFY2(checked("reserve", true, statusEnding("reserve", kEnd)).value("text").toString().contains("until 12 Jan 2027, 14:05 UTC."), machine);
            zxmrtime::setZone(QStringLiteral("Europe/Paris"));
            QVERIFY2(checked("reserve", true, statusEnding("reserve", kEnd)).value("text").toString().contains("until 12 Jan 2027, 15:05 CET."), machine);
            zxmrtime::setZone(QStringLiteral("UTC"));
        }
        // Midnight and a single-digit hour keep their zeros.
        QVERIFY(checked("reserve", true, statusEnding("reserve", 1799712000.0)).value("text").toString().contains("until 12 Jan 2027, 00:00 UTC."));
        QVERIFY(checked("reserve", true, statusEnding("reserve", 1799712000.0 + 5 * 3600 + 7 * 60)).value("text").toString().contains("until 12 Jan 2027, 05:07 UTC."));
        if (was.isEmpty()) qunsetenv("TZ"); else qputenv("TZ", was);
        tzset();
        QLocale::setDefault(QLocale(QLocale::C));
    }

    // A grant that ended gives no access: the status's `expired` is not a grant, and is said when nothing live is shown.
    void an_ended_grant_is_not_access_and_says_so() {
        const QJsonObject ended{{"ok", true}, {"grants", QJsonArray()}, {"expired", QJsonArray{endedGrant("reserve", kEnd)}}};
        const QJsonObject o = outcome("reserve", true, answered("reserve"), {}, true, ended);
        QCOMPARE(o.value("state").toString(), QStringLiteral("unconfirmed"));
        QVERIFY2(o.value("text").toString().contains("ended on 12 Jan 2027, 14:05 UTC: it gives no access now. Renew it here"), qPrintable(o.value("text").toString()));
        const QJsonObject c = checked("reserve", true, ended);
        QCOMPARE(c.value("state").toString(), QStringLiteral("failed"));
        QCOMPARE(c.value("canAsk").toBool(), true);
        QVERIFY(c.value("text").toString().contains("ended on 12 Jan 2027, 14:05 UTC"));
        QVERIFY(outcome("reserve", false, {}, "cancelled", true, ended).value("text").toString().contains("ended on 12 Jan 2027, 14:05 UTC"));
        QVERIFY(outcome("reserve", false, {}, "failed", true, ended).value("text").toString().contains("ended on 12 Jan 2027, 14:05 UTC"));
        // Another wallet's, or another module's, is not this wallet's.
        QVERIFY(!checked("other", true, ended).value("text").toString().contains("ended on"));
        const QJsonObject foreign{{"ok", true}, {"grants", QJsonArray()}, {"expired", QJsonArray{endedGrant("reserve", kEnd, "other_module")}}};
        QVERIFY(!checked("reserve", true, foreign).value("text").toString().contains("ended on"));
        // Renewed: the live grant is what is shown, and the ended one is not mentioned.
        const QJsonObject renewed{{"ok", true},
                                  {"grants", statusEnding("reserve", kEnd + 86400).value("grants")},
                                  {"expired", QJsonArray{endedGrant("reserve", kEnd)}}};
        const QJsonObject r = outcome("reserve", true, answered("reserve"), {}, true, renewed);
        QCOMPARE(r.value("state").toString(), QStringLiteral("granted"));
        QVERIFY(r.value("text").toString().contains("until 13 Jan 2027, 14:05 UTC"));
        QVERIFY(!r.value("text").toString().contains("ended on"));
        // A status without `expired` (an older wallet app) says nothing of it.
        QVERIFY(!checked("reserve", true, kNone).value("text").toString().contains("ended on"));
    }

    void the_reserves_wallet_is_found_by_its_address() {
        const QJsonObject reserves{{"wallets", QJsonArray{QJsonObject{{"name", "a"}, {"address", "4Aaa"}}, QJsonObject{{"name", "b"}, {"address", ""}},
                                                           QJsonObject{{"name", "c"}, {"address", "4Ccc"}}}}};
        QCOMPARE(walletOfReserve(reserves, "4Ccc"), QStringLiteral("c"));
        QCOMPARE(walletOfReserve(reserves, "4Zzz"), QString());
        QCOMPARE(walletOfReserve(reserves, ""), QString());
        const QJsonObject u = unknownWallet(QStringLiteral("4").repeated(95));
        QCOMPARE(u.value("state").toString(), QStringLiteral("unknown_wallet"));
        QVERIFY(u.value("text").toString().contains(QStringLiteral("cannot tell which Monero wallet")));
    }
};

QTEST_GUILESS_MAIN(GrantTest)
#include "grant_logic_test.moc"
