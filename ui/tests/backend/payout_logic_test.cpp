// The record that keeps a redemption from being paid twice (src/payout_logic.h).
#include <QJsonDocument>
#include <QtTest>

#include "payout_logic.h"

using namespace zxmrpayout;

namespace {
const QString kProgram = QString(64, QLatin1Char('a'));
const QString kOther = QString(64, QLatin1Char('b'));
const QString kTx = QString(64, QLatin1Char('9'));

QJsonObject order(int id = 5, const QString &program = kProgram) {
    return {{QStringLiteral("redemption"), id},          {QStringLiteral("program"), program},
            {QStringLiteral("reserve"), QStringLiteral("42WY")}, {QStringLiteral("address"), QStringLiteral("43L4")},
            {QStringLiteral("amount"), QStringLiteral("500000000000")}, {QStringLiteral("network"), QStringLiteral("regtest")}};
}
QString json(const QJsonObject &o) { return QString::fromUtf8(QJsonDocument(o).toJson()); }
Order read(const QJsonObject &o) {
    Order out;
    const QString why = readOrder(json(o), &out);
    if (!why.isEmpty()) qFatal("%s", qPrintable(why));
    return out;
}
}  // namespace

class PayoutLogicTest : public QObject {
    Q_OBJECT
private slots:
    void a_whole_order_is_read() {
        const Order o = read(order());
        QCOMPARE(o.redemption, 5ULL);
        QCOMPARE(o.amount, QStringLiteral("500000000000"));
        QCOMPARE(o.address, QStringLiteral("43L4"));
        QCOMPARE(o.reserve, QStringLiteral("42WY"));
    }

    void an_order_missing_a_part_is_refused() {
        for (const QString &k : order().keys()) {
            QJsonObject o = order();
            o.remove(k);
            Order out;
            QVERIFY2(!readOrder(json(o), &out).isEmpty(), qPrintable(k));
        }
        Order out;
        QJsonObject zero = order();
        zero.insert(QStringLiteral("amount"), QStringLiteral("0"));
        QVERIFY(!readOrder(json(zero), &out).isEmpty());
        QVERIFY(!readOrder(QStringLiteral("not json"), &out).isEmpty());
    }

    void a_redemption_is_paid_once() {
        const Order o = read(order());
        Records r = readRecords(false, {});
        QCOMPARE(payProblem(r, o), QString());
        // Asked: it may have gone out, whatever became of the app.
        r = readRecords(true, writeRecords(withAsked(r.all, o)));
        QVERIFY(payProblem(r, o).contains(QStringLiteral("may have gone out")));
        r = readRecords(true, writeRecords(withPaid(r.all, o, kTx, 0)));
        QVERIFY(payProblem(r, o).contains(kTx));
        // Another redemption, or the same number on another bridge, is another payment.
        QCOMPARE(payProblem(r, read(order(6))), QString());
        QCOMPARE(payProblem(r, read(order(5, kOther))), QString());
        // The wallet said that nothing was sent.
        QCOMPARE(payProblem({true, without(r.all, o)}, o), QString());
    }

    void an_unreadable_record_pays_nothing() {
        for (const QByteArray &bytes : {QByteArray(), QByteArray("{\"a"), QByteArray("[]")}) {
            const Records r = readRecords(true, bytes);
            QVERIFY(!r.ok);
            QVERIFY(!payProblem(r, read(order())).isEmpty());
        }
    }

    // A restarted wallet gives the same request id to another send.
    void another_send_under_the_same_id_is_not_this_one() {
        const Order o = read(order());
        auto status = [](const QString &to, const QString &amount) {
            return QJsonObject{{QStringLiteral("ok"), true}, {QStringLiteral("state"), QStringLiteral("cancelled")},
                               {QStringLiteral("preview"), QJsonObject{{QStringLiteral("destination"), to}, {QStringLiteral("amount"), amount}}}};
        };
        QVERIFY(sameSend(status(o.address, o.amount), o, true));
        QVERIFY(!sameSend(status(QStringLiteral("other"), o.amount), o, false));
        QVERIFY(!sameSend(status(o.address, QStringLiteral("1")), o, false));
        // It failed before there was a preview: enough just after asking, not when asked again later.
        QVERIFY(sameSend({{QStringLiteral("ok"), true}}, o, false));
        QVERIFY(!sameSend({{QStringLiteral("ok"), true}}, o, true));
    }

    void the_view_reads_its_own_bridge() {
        QJsonObject all = withPaid({}, read(order(5)), kTx, 1000);
        all = withAsked(all, read(order(5, kOther)));
        const QJsonObject mine = ofProgram(all, kProgram);
        QCOMPARE(mine.keys(), QStringList{QStringLiteral("5")});
        QCOMPARE(mine.value(QStringLiteral("5")).toObject().value(QStringLiteral("txid")).toString(), kTx);
    }
};

QTEST_GUILESS_MAIN(PayoutLogicTest)
#include "payout_logic_test.moc"
