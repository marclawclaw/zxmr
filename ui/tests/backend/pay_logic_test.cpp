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

    // Issue 66: the vault's reserve is open, and the person pays from another wallet.
    void the_wallets_to_pay_from() {
        const auto reserves = obj(R"({"state":"ok","error":"","open":"reserve","wallets":[
            {"name":"reserve","label":"Vault 4","address":"4A","open":true},
            {"name":"depositor","label":"","address":"4B","open":false}]})");
        const auto w = payWallets(reserves, QStringLiteral("4A"), true, QStringLiteral("depositor"));
        QCOMPARE(w.value("state").toString(), QStringLiteral("ok"));
        const auto reserve = w.value("wallets").toArray().at(0).toObject(), depositor = w.value("wallets").toArray().at(1).toObject();
        QCOMPARE(reserve.value("reason").toString(), QStringLiteral("This is the vault's reserve: paying from it to itself does nothing."));
        QCOMPARE(reserve.value("opening").toString(), QString());
        QCOMPARE(depositor.value("reason").toString(), QString());
        QVERIFY(depositor.value("last").toBool());
        QCOMPARE(depositor.value("opening").toString(),
                 QStringLiteral("Opening depositor closes reserve; the vault's duties wait until you reopen it."));
        // The open wallet signs no duties: it is only closed.
        QCOMPARE(payWallets(reserves, QStringLiteral("4A"), false, {}).value("wallets").toArray().at(1).toObject().value("opening").toString(),
                 QStringLiteral("Opening depositor closes reserve."));

        // The wallet app refuses to unlock a second wallet: with none open it is asked to.
        QCOMPARE(chooseWallet(w, QStringLiteral("depositor")).kind, WalletChoice::Switch);
        const auto closed = obj(R"({"state":"ok","error":"","open":"","wallets":[{"name":"depositor","label":"","address":"4B","open":false}]})");
        QCOMPARE(chooseWallet(payWallets(closed, QStringLiteral("4A"), false, {}), QStringLiteral("depositor")).kind, WalletChoice::Unlock);
        // The open one is never taken for the person's choice.
        QCOMPARE(chooseWallet(w, {}).kind, WalletChoice::Refused);
        QCOMPARE(chooseWallet(w, QStringLiteral("gone")).kind, WalletChoice::Refused);
        const auto own = chooseWallet(w, QStringLiteral("reserve"));
        QCOMPARE(own.kind, WalletChoice::Refused);
        QVERIFY(own.why.contains(QStringLiteral("reserve")));
        QCOMPARE(chooseWallet(payWallets(reserves, QStringLiteral("4C"), true, {}), QStringLiteral("reserve")).kind, WalletChoice::Ready);
        const auto none = chooseWallet(payWallets(obj(R"({"state":"failed","error":"no answer"})"), {}, false, {}), QStringLiteral("a"));
        QCOMPARE(none.kind, WalletChoice::Refused);
        QVERIFY(none.why.contains(QStringLiteral("no answer")));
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

    // The proof waits until the attestation has the payment as deep as the market asks.
    void a_payments_depth() {
        // In the pool, then in a block LEZ hasn't yet, then each block that counts.
        Payment p = paymentOf(true, obj(R"({"ok":false,"error":"monero: the transaction is not in a block yet"})"));
        QVERIFY(!p.inBlock && p.error.isEmpty());
        p = paymentOf(true, obj(R"({"ok":true,"result":{"height":1692,"confirmations":1,"attested":null,"attestedError":"the attestation does not place it: UnknownBlock"}})"));
        QVERIFY(p.inBlock && p.error.isEmpty());
        QCOMPARE(p.height, 1692);
        QCOMPARE(p.monero, 1);
        QCOMPARE(p.counted, 0);
        p = paymentOf(true, obj(R"({"ok":true,"result":{"height":1692,"confirmations":5,"attested":{"confirmations":2}}})"));
        QCOMPARE(p.monero, 5);
        QCOMPARE(p.counted, 2);
        // Refused for anything else, or no answer, it says so.
        QCOMPARE(paymentOf(true, obj(R"({"ok":true,"result":{"attested":null,"attestedError":"lez_core did not answer"}})")).error,
                 QStringLiteral("lez_core did not answer"));
        QCOMPARE(paymentOf(true, obj(R"({"ok":false,"error":"the node is syncing"})")).error, QStringLiteral("the node is syncing"));
        QVERIFY(!paymentOf(false, {}).error.isEmpty());
        // No attestation to ask: the proof itself finds out.
        QCOMPARE(paymentOf(true, obj(R"({"ok":true,"result":{"height":1,"confirmations":3}})")).counted, 3);
    }

    // Issue 67's two lines. Times are milliseconds; a window is 5 min.
    void what_is_said_of_a_payment() {
        const qint64 now = 1767351600000;
        const auto root = obj(R"({"ok":true,"result":{"config":{"second":1000,"pow":{"FraudProof":{"challenge_window":300000}}},"stalls":{"advanced_at":1767351000000}}})");
        const auto said = [&](int monero, int counted, const QJsonObject &headers) {
            Payment p;
            p.inBlock = true;
            p.height = 1692;
            p.monero = monero;
            p.counted = counted;
            return progressOf(p, 3, QStringLiteral("regtest"), root, headers, now);
        };
        const auto pushed = [&](qint64 height, qint64 claimed, qint64 ends) {
            return QJsonObject{{"height", height}, {"block", QJsonValue()},
                               {"claims", QJsonArray{QJsonObject{{"claimedAt", claimed}, {"windowEndsAt", ends}}}}};
        };
        const auto unpushed = [](qint64 height) { return QJsonObject{{"height", height}, {"block", QJsonValue()}, {"claims", QJsonArray{}}}; };
        const auto reply = [](const QJsonArray &a) { return QJsonObject{{"ok", true}, {"result", a}}; };

        Progress s = progressOf({}, 3, QStringLiteral("regtest"), {}, {}, now);
        QVERIFY(!s.ready);
        QCOMPARE(s.monero, QStringLiteral("Waiting for a Monero block"));
        QCOMPARE(s.counted, QStringLiteral("0 of 3"));

        s = said(5, 2, reply({pushed(1694, now - 250000, now + 50000)}));
        QVERIFY(!s.ready);
        QCOMPARE(s.monero, QStringLiteral("Block 1692 · 5 confirmations"));
        QCOMPARE(s.counted, QStringLiteral("2 of 3 · ready in about 1 min"));
        QVERIFY(s.hint.contains(QStringLiteral("about 5 min after it's mined")));
        QVERIFY(s.hint.contains(QStringLiteral("out of 10")));
        // Its window ended (the module never says an end in the past): the relayer finalizes it next, or nobody does.
        QCOMPARE(said(5, 2, reply({pushed(1694, now - 400000, now)})).counted, QStringLiteral("2 of 3 · ready in a moment"));
        QCOMPARE(said(5, 2, reply({pushed(1694, now - 700000, now)})).counted,
                 QStringLiteral("2 of 3 · waiting for a relayer to confirm the blocks pushed"));
        // Two blocks still to be mined, a minute each here, then the window.
        QCOMPARE(said(1, 0, reply({pushed(1692, now, now + 300000), unpushed(1693), unpushed(1694)})).counted,
                 QStringLiteral("0 of 3 · ready in about 7 min"));
        // Mined 4 blocks ago, and nobody pushed it: 10 min since the last push.
        s = said(5, 0, reply({unpushed(1692), unpushed(1693), unpushed(1694)}));
        QVERIFY2(s.counted.startsWith(QStringLiteral("0 of 3 · waiting for headers: no relayer has pushed Monero blocks since ")), qPrintable(s.counted));
        // A relayer catching up claims the blocks under the payment first.
        s = said(5, 0, reply({pushed(1691, now - 10000, now + 290000), unpushed(1692), unpushed(1693), unpushed(1694)}));
        QVERIFY2(s.counted.startsWith(QStringLiteral("0 of 3 · ready in about ")), qPrintable(s.counted));
        QCOMPARE(said(5, 2, reply({pushed(1694, now - 250000, 0)})).counted,
                 QStringLiteral("2 of 3 · waiting for a dispute over a header to end"));
        // Nothing was read of the headers: no time is made up.
        QCOMPARE(said(5, 2, {}).counted, QStringLiteral("2 of 3"));

        // What the program counts makes it ready, never what Monero does.
        QVERIFY(!said(30, 2, {}).ready);
        s = said(8, 3, {});
        QVERIFY(s.ready);
        QCOMPARE(s.counted, QStringLiteral("3 of 3 · ready to prove"));
    }

    void the_heights_to_read() {
        Payment p;
        p.inBlock = true;
        p.height = 1692;
        p.counted = 1;
        QCOMPARE(heightsOf(p, 3, {}).from, 1693);
        QCOMPARE(heightsOf(p, 3, {}).to, 1694);
        QCOMPARE(heightsOf(p, 100, {}).to - heightsOf(p, 100, {}).from, 31);
        // From the attested tip, when it is still under the payment.
        p.counted = 0;
        QCOMPARE(heightsOf(p, 3, obj(R"({"ok":true,"result":{"chain":{"tip":1680}}})")).from, 1681);
    }

    void why_the_wallet_app_did_not_answer() {
        QVERIFY(walletProblem(QStringLiteral("timeout")).contains(QStringLiteral("in time")));
        QVERIFY(walletProblem(QStringLiteral("unavailable")).contains(QStringLiteral("installed")));
        QCOMPARE(walletProblem(QStringLiteral("other")), QStringLiteral("other"));
    }
};

QTEST_GUILESS_MAIN(PayLogicTest)
#include "pay_logic_test.moc"
