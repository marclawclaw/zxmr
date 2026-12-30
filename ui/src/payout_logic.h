#pragma once

#include <QJsonObject>
#include <QString>

// What the backend decides when an operator pays a redemption from the reserve wallet
// (zxmr_ui_backend.cpp's payRedemption), with Qt Core alone: tests/backend/payout_logic_test.cpp.
//
// Paying twice pays twice, and the program knows a payment only once it is proven, which waits for
// Monero's confirmations. So the backend keeps a record of each payment in its own directory,
// written before the wallet is asked to send: an app that stops in between still knows.
namespace zxmrpayout {

// The order the view sends: { redemption, program (the bridge's, 64 hex digits), reserve (the
// vault's reserve address), address, amount (piconero, decimal), network (the bridge's) }.
struct Order {
    qulonglong redemption = 0;
    QString program;
    QString reserve;
    QString address;
    QString amount;
    QString network;
};

// "" when `json` is a whole order, else what is wrong with it. `out` is set only then.
QString readOrder(const QString &json, Order *out);

// The records, a JSON object: { "<program>/<redemption>": { state, txid, at } }. `state` is "asked"
// (the wallet was asked to send, and has not said how it ended: it may have gone out) or "paid"
// (`txid` paid it).
//
// `ok` false: the file is there and cannot be read as records, so nothing may be paid.
struct Records {
    bool ok = true;
    QJsonObject all;
};
Records readRecords(bool exists, const QByteArray &bytes);
QByteArray writeRecords(const QJsonObject &all);

QJsonObject recordOf(const QJsonObject &all, const Order &order);
QJsonObject withAsked(QJsonObject all, const Order &order);
// `at`: when the wallet sent it (ms), 0 for a transaction the person entered.
QJsonObject withPaid(QJsonObject all, const Order &order, const QString &txid, qint64 at);
QJsonObject without(QJsonObject all, const Order &order);

// "" when the redemption may be paid: nothing was asked or paid for it yet. Else why not.
QString payProblem(const Records &records, const Order &order);

// Is `status`, send_status's reply, of the send that pays `order`? The wallet numbers its sends from 1
// at each start, so after a restart the same id names another send. `sure`: a status with no preview
// to compare is not enough.
bool sameSend(const QJsonObject &status, const Order &order, bool sure);

// The records of `program`, by redemption, as the view reads them: { "<redemption>": { state, txid, at } }.
QJsonObject ofProgram(const QJsonObject &all, const QString &program);

}  // namespace zxmrpayout
