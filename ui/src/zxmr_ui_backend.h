#pragma once

#include <functional>
#include <map>
#include <set>

#include <QJsonArray>
#include <QJsonObject>
#include <QElapsedTimer>
#include <QString>
#include <QTimer>

#include "pay_logic.h"
#include "payout_logic.h"
#include "read_logic.h"
#include "select_logic.h"
#include "rep_zxmr_ui_source.h"
#include "vault_logic.h"
#include "logos_module_context.h"

// zxmr_ui's backend module. It asks the Monero wallet app (phi_monero_wallet_ui, through
// intents_module) to unlock a wallet, review a payment, share its transaction key, choose a receive
// address or come forward; it prepares the payment at phi_monero_wallet_backend itself, since only the
// module that prepared a send may hand it over for review; and it proves the payment with
// zxmr_module, handing it the key, which never reaches the view. And it relays the view's calls to
// the core modules (callModule), from an allow-list (relay_logic.h): Basecamp sandboxes a view with
// a backend module, which then reaches that backend only.
class ZxmrUiBackend : public ZxmrUiSimpleSource,
                      public LogosModuleContext
{
public:
    void payDeposit(QString orderJson) override;
    void cancelPay() override;
    void listPayWallets(QString reserve, QString network) override;
    void usePayment(QString orderJson, QString txid, QString txKey) override;
    void cancelProve(qulonglong deposit) override;
    void prove(qulonglong deposit) override;
    void forgetProof(qulonglong deposit) override;
    void keepProofs(QString program) override;
    void checkSend() override;
    void dismissPay() override;
    void payRedemption(QString orderJson) override;
    void notePayout(QString orderJson, QString txid) override;
    void forgetPayout(QString orderJson) override;
    void checkPayout() override;
    void readPayouts(QString program) override;
    void chooseAddress(QString label) override;
    void chooseReserve(QString network) override;
    void selectAccount(QString role, QString network) override;
    void pickAccount(QString ref) override;
    void cancelAccountSelect() override;
    void retryAccountSelect() override;
    void manageWallets() override;
    void automateWallet(QString wallet) override;
    void automateReserve(QString address, QString network) override;
    void checkAutomation(QString wallet) override;
    void listReserveWallets(QString network) override;
    void unlockReserve(QString wallet, QString network) override;
    void openVault(QString orderJson) override;
    void dismissVault() override;
    void readReserveBalance(QString wallet) override;
    void openLezWallet() override;
    void watchLezWallet(bool on) override;
    void describeSetup(QString role, QString factsJson) override;
    void callModule(QString callId, QString module, QString method, QString argsJson, int timeoutMs) override;

protected:
    void onContextReady() override;

private:
    // The wallet's accounts with the names it keeps for them (lez_core's labels), for the picker.
    void nameAccounts(QVariantList rows, std::function<void(QVariantList)> done);
    void markUnusable(QVariantList rows, std::function<void(QVariantList)> done);
    // No wallet app provides `lez.accounts.select`: zXMR lists lez_core's public accounts in the receipt's shape.
    void listAccounts(quint64 seq, const QString &role, const QString &network);
    // Raise `lez.accounts.select` for `network`, the LEZ network the wallet is on, and take its answer.
    void raiseSelect(quint64 seq, const QString &role, const QString &network);
    void checkNamed(quint64 seq, const QString &role, const QString &network, const zxmrselect::Receipt &receipt);
    void publishFailed(const QJsonObject &failed, std::function<void()> retry);

    // `answered(callId, payload)`, from the event loop: never from inside the slot or an IPC read.
    void answerLater(const QString &callId, const QString &payload);

    // An intent's answer: ok, its data, or its error (intents_module's: cancelled, bad_request,
    // failed, unavailable, not_declared, timeout).
    using Answer = std::function<void(bool ok, const QJsonObject &data, const QString &error)>;
    // Gives the request's number. `withinMs`: withdrawn after that, answered `timeout` (0: never).
    quint64 ask(const QString &intent, const QJsonObject &params, Answer answer, int withinMs = 0);
    void fetchResult(const QString &handle);
    void cancelRequest(const QString &handle, const QString &receipt);
    // Take a request back: its answer never comes. False if it was answered, or never made.
    bool withdraw(quint64 ask);
    struct Pending { QString receipt; Answer answer; QString intent; quint64 id; };
    std::map<QString, Pending> m_asks;
    std::set<quint64> m_openAsks;
    quint64 m_askSeq = 0;

    // A zxmr_module call that is a background job (job_logic.h): `start` makes the call and gives
    // its reply to the callback it is handed (answered, { ok, result | error }); then job_status is
    // polled each second. `current` says whether the flow is still the one that asked (else it
    // stops without a word), `note` gets the job's sentence while it runs (and whether it is on its LEZ transaction), and `done` the
    // { ok, result | error } the blocking call used to answer, once the job ends.
    using JobReply = std::function<void(bool answered, const QJsonObject &reply)>;
    using JobStart = std::function<void(JobReply)>;
    using JobCurrent = std::function<bool()>;
    using JobNote = std::function<void(const QString &text, bool sending)>;
    void followJob(const JobStart &start, const JobCurrent &current, const JobNote &note, const JobReply &done);
    void pollJob(qulonglong job, int failedPolls, const JobCurrent &current, const JobNote &note, const JobReply &done);

    // The pay flow, one at a time: it ends when the wallet app has sent the payment.
    struct Order { qulonglong deposit = 0; QString reserve, amount, network, wallet, program; int confirmations = 0; };
    bool readOrder(const QString &orderJson, Order *order) const;
    bool busy() const;
    void publish(const QString &step, const QString &state, const QString &error = QString());
    QJsonObject readPayWallets(const QString &reserve, const QString &network, bool duties);
    void openThenPrepare();
    void askSwitch();
    void awaitSwitch(quint64 flow, qint64 until);
    void prepareSend();
    void reviewed(bool ok, const QJsonObject &data, const QString &error);
    QString m_lastPayWallet;

    // The payments to prove, by deposit: each is followed until it is proven, which the person does once the
    // attestation has it deep enough. Any number at a time, beside a payment. `flow` tells an answer to an older one; `ask` is the request
    // for the key.
    struct Proof { Order order; QString txid, key; quint64 flow = 0, ask = 0; zxmrpay::Progress progress; };
    std::map<qulonglong, Proof> m_proofs;
    quint64 m_proofFlow = 0;
    QJsonObject m_proofsShown;
    void track(const Order &order, const QString &txid, const QString &key);
    Proof *proofOf(qulonglong deposit, quint64 flow);
    void dropProof(qulonglong deposit);
    bool isProving(qulonglong deposit) const;
    void publishProof(const Proof &proof, const QString &step, const QString &state, const QString &error = QString(),
                      const QString &note = QString());
    void readProgress(qulonglong deposit, quint64 flow);
    void showProgress(qulonglong deposit, quint64 flow, const zxmrpay::Payment &payment, const QJsonObject &attestation,
                      const QJsonObject &headers);
    void proveNow(const Proof &proof);

    // Paying a redemption, one at a time.
    bool payoutBusy() const;
    void publishPayout(const QString &step, const QString &state, const QString &error = QString());
    void preparePayout();
    void payoutReviewed(bool ok, const QJsonObject &data, const QString &error, bool again = false);
    QString payoutsPath() const;
    zxmrpayout::Records loadPayouts() const;
    bool savePayouts(const QJsonObject &all);
    zxmrpayout::Order m_payout;
    QString m_payoutWallet, m_payoutState, m_payoutRequest, m_payoutTxid;
    quint64 m_payoutFlow = 0;

    // Opening a vault, one at a time.
    bool vaultBusy() const;
    void publishVault(const QString &step, const QString &state, const QString &error = QString(),
                      const QString &note = QString(), const QJsonObject &refusal = {}, bool unsure = false);
    void publishReserves(const QJsonObject &status, const QJsonObject &wallets, const QString &network);
    void checkReserve();
    void registerNow();
    // Selecting a LEZ account: the role and network asked, and what was offered.
    QString m_selectRole;
    QString m_selectNetwork;
    QJsonArray m_selectOffered;
    // Who offered them ("wallet": the intent's receipt, "zxmr": the fallback's list) and the note on the receipt.
    QString m_selectVia = QStringLiteral("wallet");
    QString m_selectNote;
    quint64 m_selectSeq = 0;
    // The read that failed (lez_core did not answer), as published, and how to make only it again.
    QJsonObject m_selectFailed;
    std::function<void()> m_selectRetry;
    bool m_selectRetrying = false;
    quint64 m_selectFailures = 0;
    void publishSelect(const QJsonObject &selection);
    void dropSelectIntent();
    // The node's own sends step aside while the selection needs the LEZ wallet: renewed by `m_aside`.
    void stepAside(int ms);
    bool m_asideHeld = false;
    QString m_selectState; // of the last selection published
    QElapsedTimer m_asideSince;
    QTimer *m_aside = nullptr;
    // Asking for access to the reserve wallet: one request at a time.
    bool m_automating = false;
    void automate(const QString &wallet);
    // The time zone Settings holds (zxmr_module's config `timeZone`), read before a time is worded, so a
    // change shows in the next text with no restart (src/time_logic.h).
    void refreshTimeZone();
    zxmrvault::Order m_vault;
    QString m_vaultState;
    quint64 m_vaultFlow = 0;

    // What is being read, for readingJson (read_logic.h): the account of the relayed calls, a clock
    // for it, and a tick that restates the wait each second while a read is out.
    qint64 now();
    void publishReading(bool settled = false);
    void tickReading();
    void askSync();
    zxmrread::Tracker m_reads;
    QElapsedTimer m_clock;
    QTimer *m_tick = nullptr;
    // Has the view read again what got no answer (Tracker::settled).
    QTimer *m_retry = nullptr;
    void readAgainIn(int ms);
    QString m_reading;
    bool m_syncAsking = false;
    qint64 m_syncAt = 0;
    quint64 m_readingSeq = 0;

    // Whether the LEZ wallet is unlocked (the person does that in the LEZ App).
    QTimer *m_watch = nullptr;
    // The answers of describeSetup, by role.
    QJsonObject m_setup;
    void probeLezWallet();

    Order m_order;
    QString m_step, m_state, m_requestId;
    // The request the person is answering in the wallet app.
    quint64 m_ask = 0;
    // Each flow's number: an answer to an older one is dropped.
    quint64 m_flow = 0;
};
