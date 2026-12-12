// The decisions of paying a deposit from the Monero wallet app (src/pay_logic.h).
#include <QJsonArray>
#include <QJsonDocument>
#include <QtTest>

#include "pay_logic.h"

using namespace zxmrpay;

namespace {
QJsonObject obj(const char *json) { return QJsonDocument::fromJson(QByteArray(json)).object(); }
const QString kTx = QStringLiteral("9990b87991e6113c7d5f866ff77dc76f1cf47be3143bbd2f5ee38e9fe280779a");
}  // namespace

class PayLogicTest : public QObject {
    Q_OBJECT
private slots:
    void amounts() {
        QCOMPARE(xmrOf(QStringLiteral("2500000000000")), QStringLiteral("2.5"));
        QCOMPARE(xmrOf(QStringLiteral("1")), QStringLiteral("0.000000000001"));
        QCOMPARE(xmrOf(QStringLiteral("1000000000000")), QStringLiteral("1"));
        QCOMPARE(xmrOf(QStringLiteral("18446744073709551615")), QStringLiteral("18446744.073709551615"));
        QCOMPARE(xmrOf(QStringLiteral("000120")), QStringLiteral("0.00000000012"));
        QCOMPARE(xmrOf(QStringLiteral("0")), QString());
        QCOMPARE(xmrOf(QStringLiteral("1.5")), QString());
        QCOMPARE(xmrOf(QString()), QString());
    }

    void ids_and_keys() {
        QCOMPARE(txidOf(kTx.toUpper()), kTx);
        QCOMPARE(txidOf(QStringLiteral("abc")), QString());
        QCOMPARE(firstTxid(QJsonValue(QStringLiteral("nope,") + kTx)), kTx);
        QCOMPARE(firstTxid(QJsonValue(QJsonArray{kTx})), kTx);
        QCOMPARE(firstTxid(QJsonValue(QString())), QString());
        QVERIFY(isTxKey(QString(64, QLatin1Char('a'))));
        QVERIFY(isTxKey(QString(128, QLatin1Char('a'))));
        QVERIFY(!isTxKey(QString(63, QLatin1Char('a'))));
        QVERIFY(!isTxKey(QString(64, QLatin1Char('g'))));
        QVERIFY(!isTxKey(QString()));
    }

    void an_open_wallet_on_the_network_is_used() {
        const auto c = chooseWallet(obj(R"({"ok":true,"state":"syncing","wallet":"w1","network":"stagenet"})"), {},
                                    QStringLiteral("stagenet"), {});
        QCOMPARE(c.kind, WalletChoice::Ready);
        QCOMPARE(c.wallet, QStringLiteral("w1"));
    }

    void an_open_wallet_on_another_network_is_refused() {
        const auto c = chooseWallet(obj(R"({"ok":true,"state":"ready","wallet":"w1","network":"mainnet"})"), {},
                                    QStringLiteral("stagenet"), {});
        QCOMPARE(c.kind, WalletChoice::WrongNetwork);
        QVERIFY(c.why.contains(QStringLiteral("mainnet")));
    }

    void the_one_wallet_on_the_network_is_unlocked() {
        const auto wallets = obj(R"({"ok":true,"wallets":[
            {"name":"main","network":"mainnet"},{"name":"test","network":"stagenet"},
            {"name":"watch","network":"stagenet","viewOnly":true}]})");
        const auto none = obj(R"({"ok":true,"state":"no_wallet","wallet":""})");
        auto c = chooseWallet(none, wallets, QStringLiteral("stagenet"), {});
        QCOMPARE(c.kind, WalletChoice::Unlock);
        QCOMPARE(c.wallet, QStringLiteral("test"));
        // None on the network, or several: the person chooses in the wallet app.
        QCOMPARE(chooseWallet(none, wallets, QStringLiteral("testnet"), {}).kind, WalletChoice::Manage);
        const auto two = obj(R"({"wallets":[{"name":"a","network":"regtest"},{"name":"b","network":"regtest"}]})");
        QCOMPARE(chooseWallet(none, two, QStringLiteral("regtest"), {}).kind, WalletChoice::Manage);
        c = chooseWallet(none, two, QStringLiteral("regtest"), QStringLiteral("b"));
        QCOMPARE(c.kind, WalletChoice::Unlock);
        QCOMPARE(c.wallet, QStringLiteral("b"));
    }

    void no_backend_is_unavailable() {
        QCOMPARE(chooseWallet({}, {}, QStringLiteral("regtest"), {}).kind, WalletChoice::Unavailable);
        QCOMPARE(chooseWallet(obj(R"({"ok":false,"error":"x"})"), {}, QStringLiteral("regtest"), {}).kind,
                 WalletChoice::Unavailable);
    }

    void a_broadcast_gives_its_txid() {
        const auto o = afterReview(true, QJsonValue(kTx), {}, {});
        QCOMPARE(o.kind, ReviewOutcome::Sent);
        QCOMPARE(o.txid, kTx);
        QVERIFY(!o.cancel);
        QCOMPARE(afterReview(true, QJsonValue(QString()), {}, {}).kind, ReviewOutcome::Uncertain);
    }

    // The wallet README's rule: on a refusal, read send_status before anything else.
    void a_refusal_reads_the_send() {
        // Declined on the sheet: still previewed, so cancel it; nothing went out.
        auto o = afterReview(false, {}, QStringLiteral("cancelled"), obj(R"({"ok":true,"state":"previewed"})"));
        QCOMPARE(o.kind, ReviewOutcome::NotSent);
        QVERIFY(o.cancel);
        // `failed`, but the send says it went out: the payment is made.
        o = afterReview(false, {}, QStringLiteral("failed"),
                        obj(QStringLiteral(R"({"ok":true,"state":"sent","txids":"%1"})").arg(kTx).toUtf8().constData()));
        QCOMPARE(o.kind, ReviewOutcome::Sent);
        QCOMPARE(o.txid, kTx);
        // `failed`, and the backend failed it (a split, an expired preview): safe to pay again.
        o = afterReview(false, {}, QStringLiteral("failed"),
                        obj(R"({"ok":true,"state":"failed","error":"preview expired"})"));
        QCOMPARE(o.kind, ReviewOutcome::NotSent);
        QVERIFY(!o.cancel);
        QVERIFY(o.why.contains(QStringLiteral("preview expired")));
        // `failed` while it may be broadcasting, or the backend forgot it: never pay again on that.
        for (const char *st : {R"({"ok":true,"state":"committing"})", R"({"ok":true,"state":"unknown"})",
                               R"({"ok":false,"error":"unknown requestId"})"}) {
            o = afterReview(false, {}, QStringLiteral("failed"), obj(st));
            QCOMPARE(o.kind, ReviewOutcome::Uncertain);
            QVERIFY(!o.cancel);
        }
        // An intents_module error (timeout, unavailable) is no different.
        o = afterReview(false, {}, QStringLiteral("timeout"), obj(R"({"ok":true,"state":"preparing"})"));
        QCOMPARE(o.kind, ReviewOutcome::NotSent);
        QVERIFY(o.cancel);
    }
};

QTEST_GUILESS_MAIN(PayLogicTest)
#include "pay_logic_test.moc"
