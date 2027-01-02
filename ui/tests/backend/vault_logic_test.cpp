// What the backend decides when a person opens a vault (src/vault_logic.h).
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QtTest>

#include "vault_logic.h"

using namespace zxmrvault;

namespace {

const QString kReserve = QStringLiteral(
    "41jZTxZwkdXPMNcvBEMFTwBupMzLKzoMxBxsNzdKvu4wfDRffcAF6GU2vzWDqLa4gxgeMkdqkRNFj85fc3Ts6dJZPuoydKm");

QJsonObject obj(const char *json) { return QJsonDocument::fromJson(QByteArray(json)).object(); }

QString orderJson(const QJsonObject &changes = {}) {
    QJsonObject o{{QStringLiteral("market"), 6}, {QStringLiteral("index"), 0}, {QStringLiteral("reserve"), kReserve},
                  {QStringLiteral("collateral"), QStringLiteral("5000000000")}, {QStringLiteral("bondBps"), 500},
                  {QStringLiteral("feeBps"), 30}, {QStringLiteral("network"), QStringLiteral("regtest")},
                  {QStringLiteral("wallet"), QStringLiteral("reserve-north")}};
    for (auto it = changes.begin(); it != changes.end(); ++it) o.insert(it.key(), it.value());
    return QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact));
}

}  // namespace

class VaultLogicTest : public QObject {
    Q_OBJECT
private slots:
    void a_whole_order_is_read() {
        Order o;
        QCOMPARE(readOrder(orderJson(), &o), QString());
        QCOMPARE(o.market, 6ULL);
        QCOMPARE(o.index, 0ULL);
        QCOMPARE(o.reserve, kReserve);
        QCOMPARE(o.collateral, QStringLiteral("5000000000"));
        QCOMPARE(o.bondBps, 500);
        QCOMPARE(o.feeBps, 30);
        QCOMPARE(o.wallet, QStringLiteral("reserve-north"));
        QCOMPARE(QJsonDocument::fromJson(termsJson(o).toUtf8()).object(),
                 obj("{\"bond_bps\":500,\"operator_fee_bps\":30}"));
    }

    void collateral_keeps_every_digit() {
        Order o;
        // Beyond a double's 2^53: a u128 in decimal.
        QCOMPARE(readOrder(orderJson({{QStringLiteral("collateral"), QStringLiteral("00123456789012345678901234567890")}}), &o), QString());
        QCOMPARE(o.collateral, QStringLiteral("123456789012345678901234567890"));
    }

    void an_order_with_something_wrong_is_refused_data() {
        QTest::addColumn<QString>("field");
        QTest::addColumn<QJsonValue>("value");
        QTest::addColumn<QString>("why");
        QTest::newRow("market") << "market" << QJsonValue(-1) << "market";
        QTest::newRow("market text") << "market" << QJsonValue(QStringLiteral("6")) << "market";
        QTest::newRow("index") << "index" << QJsonValue(70000) << "collateral";
        QTest::newRow("integrated address") << "reserve" << QJsonValue(kReserve + QStringLiteral("abcdefghijk")) << "standard";
        QTest::newRow("no reserve") << "reserve" << QJsonValue(QString()) << "standard";
        QTest::newRow("no collateral") << "collateral" << QJsonValue(QStringLiteral("0")) << "nothing";
        QTest::newRow("fractional collateral") << "collateral" << QJsonValue(QStringLiteral("1.5")) << "whole";
        QTest::newRow("negative collateral") << "collateral" << QJsonValue(QStringLiteral("-5")) << "whole";
        QTest::newRow("bond") << "bondBps" << QJsonValue(10001) << "bond";
        QTest::newRow("fee") << "feeBps" << QJsonValue(0.5) << "fee";
        QTest::newRow("no network") << "network" << QJsonValue(QString()) << "network";
        QTest::newRow("no wallet") << "wallet" << QJsonValue(QString()) << "wallet";
    }
    void an_order_with_something_wrong_is_refused() {
        QFETCH(QString, field);
        QFETCH(QJsonValue, value);
        QFETCH(QString, why);
        Order o;
        const QString e = readOrder(orderJson({{field, value}}), &o);
        QVERIFY2(e.contains(why), qPrintable(e));
        QCOMPARE(o.market, 0ULL);  // nothing set
        QVERIFY(!readOrder(QStringLiteral("nope"), &o).isEmpty());
    }

    void the_wallets_to_choose_from() {
        const QJsonObject status = obj("{\"ok\":true,\"state\":\"ready\",\"wallet\":\"reserve-north\",\"network\":\"regtest\"}");
        const QJsonObject wallets = obj(
            "{\"ok\":true,\"wallets\":["
            "{\"name\":\"reserve-north\",\"network\":\"regtest\",\"label\":\"North\",\"viewOnly\":false,\"address\":\"\"},"
            "{\"name\":\"cold\",\"network\":\"regtest\",\"viewOnly\":false,\"address\":\"41cold\"},"
            "{\"name\":\"watch\",\"network\":\"regtest\",\"viewOnly\":true,\"address\":\"41watch\"},"
            "{\"name\":\"main\",\"network\":\"stagenet\",\"viewOnly\":false,\"address\":\"5main\"}]}");
        const QJsonObject receive = obj("{\"ok\":true,\"address\":\"41north\"}");
        const QJsonObject r = reserveWallets(status, wallets, receive, QStringLiteral("regtest"));
        QCOMPARE(r.value(QStringLiteral("state")).toString(), QStringLiteral("ok"));
        QCOMPARE(r.value(QStringLiteral("open")).toString(), QStringLiteral("reserve-north"));
        const QJsonArray list = r.value(QStringLiteral("wallets")).toArray();
        // Not view-only, not another network's.
        QCOMPARE(list.size(), 2);
        QCOMPARE(list.at(0).toObject().value(QStringLiteral("name")).toString(), QStringLiteral("reserve-north"));
        // The registry has no address for the open wallet: receive_info's.
        QCOMPARE(list.at(0).toObject().value(QStringLiteral("address")).toString(), QStringLiteral("41north"));
        QVERIFY(list.at(0).toObject().value(QStringLiteral("open")).toBool());
        QCOMPARE(list.at(1).toObject().value(QStringLiteral("address")).toString(), QStringLiteral("41cold"));
        QVERIFY(!list.at(1).toObject().value(QStringLiteral("open")).toBool());

        // None open: no address is invented for a wallet the registry does not know it of.
        const QJsonObject closed = reserveWallets(obj("{\"ok\":true,\"state\":\"closed\"}"), wallets, {}, QStringLiteral("regtest"));
        QCOMPARE(closed.value(QStringLiteral("open")).toString(), QString());
        QCOMPARE(closed.value(QStringLiteral("wallets")).toArray().at(0).toObject().value(QStringLiteral("address")).toString(), QString());

        const QJsonObject down = reserveWallets(status, obj("{\"ok\":false,\"error\":\"not loaded\"}"), {}, QStringLiteral("regtest"));
        QCOMPARE(down.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QCOMPARE(down.value(QStringLiteral("error")).toString(), QStringLiteral("not loaded"));
        QCOMPARE(reserveWallets(status, {}, {}, QStringLiteral("regtest")).value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
    }

    void the_reserve_picked_in_the_wallet_app_is_its_primary_address() {
        const QJsonObject answer = obj(
            "{\"address\":\"41jZ\",\"wallet\":\"north\",\"network\":\"regtest\",\"accountIndex\":0,"
            "\"addressIndex\":0,\"label\":\"\"}");
        const QJsonObject ok = reservePick(true, answer, QString(), QStringLiteral("regtest"));
        QCOMPARE(ok.value("state").toString(), QStringLiteral("ok"));
        QCOMPARE(ok.value("wallet").toString(), QStringLiteral("north"));
        QCOMPARE(ok.value("address").toString(), QStringLiteral("41jZ"));
        QCOMPARE(ok.value("error").toString(), QString());
        // Nothing is the reserve before a pick, and a pick that did not happen names nothing.
        const QJsonObject cancelled = reservePick(false, {}, QStringLiteral("cancelled"), QStringLiteral("regtest"));
        QCOMPARE(cancelled.value("state").toString(), QStringLiteral("cancelled"));
        QCOMPARE(cancelled.value("address").toString(), QString());
        const QJsonObject failed = reservePick(false, {}, QStringLiteral("busy"), QStringLiteral("regtest"));
        QCOMPARE(failed.value("state").toString(), QStringLiteral("failed"));
        QCOMPARE(failed.value("error").toString(), QStringLiteral("busy"));
    }

    void a_subaddress_or_another_network_is_not_a_reserve() {
        QJsonObject sub = obj("{\"address\":\"84ab\",\"wallet\":\"north\",\"network\":\"regtest\",\"addressIndex\":3}");
        const QJsonObject s = reservePick(true, sub, QString(), QStringLiteral("regtest"));
        QCOMPARE(s.value("state").toString(), QStringLiteral("failed"));
        QVERIFY(s.value("error").toString().contains(QStringLiteral("primary address")));
        QCOMPARE(s.value("address").toString(), QString());
        sub.insert("addressIndex", 0);
        const QJsonObject other = reservePick(true, sub, QString(), QStringLiteral("testnet"));
        QCOMPARE(other.value("state").toString(), QStringLiteral("failed"));
        QCOMPARE(other.value("error").toString(), QStringLiteral("north is on regtest; this bridge is on testnet"));
        // An answer without an index cannot be told from a subaddress's; one without an address is no pick.
        QCOMPARE(reservePick(true, obj("{\"address\":\"41jZ\",\"wallet\":\"n\"}"), QString(), QString()).value("state").toString(),
                 QStringLiteral("failed"));
        QCOMPARE(reservePick(true, obj("{\"wallet\":\"n\",\"addressIndex\":0}"), QString(), QString()).value("state").toString(),
                 QStringLiteral("failed"));
    }

    void the_wallet_must_be_the_open_one_on_the_network() {
        const QJsonObject ready = obj("{\"ok\":true,\"state\":\"syncing\",\"wallet\":\"reserve-north\",\"network\":\"regtest\"}");
        QCOMPARE(openProblem(ready, QStringLiteral("reserve-north"), QStringLiteral("regtest")), QString());
        QVERIFY(openProblem(ready, QStringLiteral("cold"), QStringLiteral("regtest")).contains(QStringLiteral("not cold")));
        QVERIFY(openProblem(ready, QStringLiteral("reserve-north"), QStringLiteral("mainnet")).contains(QStringLiteral("regtest")));
        QVERIFY(!openProblem(obj("{\"ok\":true,\"state\":\"closed\"}"), QStringLiteral("reserve-north"), QStringLiteral("regtest")).isEmpty());
        QVERIFY(!openProblem({}, QStringLiteral("reserve-north"), QStringLiteral("regtest")).isEmpty());
        QVERIFY(!openProblem(obj("{\"ok\":false,\"error\":\"gone\"}"), QStringLiteral("a"), QStringLiteral("regtest")).isEmpty());
    }

    // The signature needs the wallet's grant: only an open one for this module and this wallet counts.
    void the_grant_must_be_in_force_data() {
        QTest::addColumn<QString>("json");
        QTest::addColumn<int>("kind");
        const QString open = "{\"wallet\":\"reserve-north\",\"module\":\"zxmr_module\",\"scope\":\"duties\",\"hot\":true,\"open\":true}";
        const QString closed = "{\"wallet\":\"reserve-north\",\"module\":\"zxmr_module\",\"scope\":\"duties\",\"hot\":true,\"open\":false}";
        const QString other = "{\"wallet\":\"reserve-north\",\"module\":\"other_module\",\"open\":true}";
        const QString elsewhere = "{\"wallet\":\"cold\",\"module\":\"zxmr_module\",\"open\":true}";
        auto grants = [](const QString &g) { return "{\"ok\":true,\"grants\":[" + g + "]}"; };
        QTest::newRow("open") << grants(open) << int(GrantCheck::Open);
        QTest::newRow("granted, not open") << grants(closed) << int(GrantCheck::NotOpen);
        QTest::newRow("another module's") << grants(other) << int(GrantCheck::None);
        QTest::newRow("another wallet's") << grants(elsewhere) << int(GrantCheck::None);
        QTest::newRow("none") << grants(QString()) << int(GrantCheck::None);
        QTest::newRow("the right one among others") << grants(other + "," + elsewhere + "," + open) << int(GrantCheck::Open);
        QTest::newRow("no automation") << QString("{\"ok\":false,\"error\":\"no such method\"}") << int(GrantCheck::Unavailable);
        QTest::newRow("no answer") << QString("{}") << int(GrantCheck::Unavailable);
    }
    void the_grant_must_be_in_force() {
        QFETCH(QString, json);
        QFETCH(int, kind);
        const GrantCheck c = grantOn(QJsonDocument::fromJson(json.toUtf8()).object(), QStringLiteral("zxmr_module"),
                                     QStringLiteral("reserve-north"));
        QCOMPARE(int(c.kind), kind);
        QCOMPARE(c.why.isEmpty(), kind == GrantCheck::Open);
    }

    void the_reserves_balance_is_the_open_wallets() {
        const QJsonObject open = obj("{\"ok\":true,\"state\":\"ready\",\"wallet\":\"reserve-north\",\"network\":\"regtest\"}");
        const QJsonObject bal = obj("{\"ok\":true,\"balanceXmr\":\"12.5\",\"unlockedXmr\":\"10\"}");
        const QJsonObject r = reserveBalance(open, bal, QStringLiteral("reserve-north"));
        QCOMPARE(r.value(QStringLiteral("state")).toString(), QStringLiteral("ok"));
        QCOMPARE(r.value(QStringLiteral("balanceXmr")).toString(), QStringLiteral("12.5"));
        QCOMPARE(r.value(QStringLiteral("unlockedXmr")).toString(), QStringLiteral("10"));
        // Another wallet is open, or none: nothing is read, and nothing is invented.
        QCOMPARE(reserveBalance(open, bal, QStringLiteral("cold")).value(QStringLiteral("state")).toString(), QStringLiteral("closed"));
        QCOMPARE(reserveBalance(obj("{\"ok\":true,\"state\":\"closed\"}"), {}, QStringLiteral("reserve-north")).value(QStringLiteral("balanceXmr")).toString(), QString());
        QCOMPARE(reserveBalance(open, obj("{\"ok\":false,\"busy\":true}"), QStringLiteral("reserve-north")).value(QStringLiteral("state")).toString(), QStringLiteral("busy"));
        const QJsonObject failed = reserveBalance(open, obj("{\"ok\":false,\"error\":\"no sync\"}"), QStringLiteral("reserve-north"));
        QCOMPARE(failed.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QCOMPARE(failed.value(QStringLiteral("error")).toString(), QStringLiteral("no sync"));
    }

    void the_registration_outcome() {
        // zxmr_module's JSON, plain or encoded once more.
        QCOMPARE(decodeReply(QStringLiteral("{\"ok\":true,\"result\":{}}")).value(QStringLiteral("ok")).toBool(), true);
        QCOMPARE(decodeReply(QStringLiteral("\"{\\\"ok\\\":false,\\\"error\\\":\\\"not approved\\\"}\"")).value(QStringLiteral("error")).toString(),
                 QStringLiteral("not approved"));
        QVERIFY(afterRegister(true, obj("{\"ok\":true,\"result\":{}}")).ok);
        const Registered refused = afterRegister(true, obj("{\"ok\":false,\"error\":\"not approved\"}"));
        QVERIFY(!refused.ok);
        QCOMPARE(refused.error, QStringLiteral("not approved"));
        QVERIFY(!refused.sending && !refused.unsure && refused.refusal.isEmpty());
        QVERIFY(!afterRegister(true, obj("{\"ok\":false}")).error.isEmpty());
        // What the job said of its LEZ transaction is kept.
        const Registered poor = afterRegister(true, obj("{\"ok\":false,\"error\":\"Not enough LGO.\",\"sending\":true,"
                                                        "\"unsure\":false,\"refusal\":{\"kind\":\"funds\"}}"));
        QVERIFY(poor.sending && !poor.unsure);
        QCOMPARE(poor.refusal.value(QStringLiteral("kind")).toString(), QStringLiteral("funds"));
        // No answer: the job may have been queued all the same.
        QVERIFY(!afterRegister(false, {}).ok);
        QVERIFY(afterRegister(false, {}).unsure);
        QVERIFY(!afterRegister(true, {}).ok);
    }
};

QTEST_GUILESS_MAIN(VaultLogicTest)
#include "vault_logic_test.moc"
