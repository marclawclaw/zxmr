#pragma once

#include <functional>
#include <map>

#include <QJsonObject>
#include <QString>

#include "rep_zxmr_ui_source.h"
#include "logos_module_context.h"

// zxmr_ui's backend module. It asks the Monero wallet app (monero_wallet_ui, through
// intents_module) to unlock a wallet, review a payment, share its transaction key, choose a receive
// address or come forward; it prepares the payment at monero_wallet_backend itself, since only the
// module that prepared a send may hand it over for review; and it proves the payment with
// zxmr_module, handing it the key, which never reaches the view.
class ZxmrUiBackend : public ZxmrUiSimpleSource,
                      public LogosModuleContext
{
public:
    void payDeposit(QString orderJson) override;
    void proveTxid(QString orderJson, QString txid) override;
    void askTxKey() override;
    void prove() override;
    void checkSend() override;
    void dismissPay() override;
    void chooseAddress(QString label) override;
    void manageWallets() override;

protected:
    void onContextReady() override;

private:
    // An intent's answer: ok, its data, or its error (intents_module's: cancelled, bad_request,
    // failed, unavailable, not_declared, timeout).
    using Answer = std::function<void(bool ok, const QJsonObject &data, const QString &error)>;
    void ask(const QString &intent, const QJsonObject &params, Answer answer);
    void fetchResult(const QString &handle);
    struct Pending { QString receipt; Answer answer; };
    std::map<QString, Pending> m_asks;

    // The pay flow, one at a time.
    struct Order { qulonglong deposit = 0; QString reserve, amount, network, wallet; };
    bool readOrder(const QString &orderJson);
    bool busy() const;
    void publish(const QString &step, const QString &state, const QString &error = QString());
    void unlockThenPrepare();
    void prepareSend();
    void reviewed(bool ok, const QJsonObject &data, const QString &error);
    void askKey();
    void proveNow();

    Order m_order;
    QString m_step, m_state, m_requestId, m_txid, m_txKey;
    // Each flow's number: an answer to an older one is dropped.
    quint64 m_flow = 0;
};
