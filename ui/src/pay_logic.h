#pragma once

#include <QJsonArray>
#include <QJsonObject>
#include <QString>

// The decisions of paying a deposit from the Monero wallet app, without the calls: which wallet,
// what a review_send answer means, the amounts and ids the intents carry. ZxmrUiBackend makes the
// calls; tests/backend checks these with Qt Core alone.
namespace zxmrpay {

// `atomic` piconero (a decimal string) as XMR with at most 12 decimals and no trailing zeros
// ("2500000000000" → "2.5"), as review_send's exactAmount takes it. "" if it is not an amount.
QString xmrOf(const QString &atomic);

// A transaction id: 64 hex digits, lower-cased. "" if not one.
QString txidOf(const QString &s);

// The first of review_send's `txids` (a comma-separated string, or an array as send_status may
// give it). "" if none is a transaction id.
QString firstTxid(const QJsonValue &txids);

// A transaction key as monero.wallet.tx_key gives it: hex, 32 bytes or more in 32-byte keys.
bool isTxKey(const QString &key);

// The wallets a deposit may be paid from, for `payWalletsJson`: { state: "ok" | "failed", error, wallets:
// [{ name, label, open, last, reason, opening, closes }] }. `reserves` is zxmrvault::reserveWallets' answer, `reserve` the
// vault's address: its own wallet is listed with the `reason` it cannot pay. The wallet backend holds one wallet open
// at a time, so a closed one names the open wallet it `closes`, and `opening` says so; `openOnDuty`: the open one signs a vault's duties for
// the node. `last` is the wallet paid from before. None is chosen here: the person does that.
QJsonObject payWallets(const QJsonObject &reserves, const QString &reserve, bool openOnDuty, const QString &last);

// Before preparing: may `wallet`, the one the person chose, pay now. `wallets` is payWallets' answer.
struct WalletChoice {
    enum Kind {
        Ready,   // it is open
        Unlock,  // no wallet is open: raise monero.wallet.unlock { wallet }
        Switch,  // another is open: the wallet app refuses to unlock a second, so the person switches there
        Refused  // `why`
    };
    Kind kind;
    QString why;
};
WalletChoice chooseWallet(const QJsonObject &wallets, const QString &wallet);

// What a review_send answer means for the payment. `ok`/`txids`/`error` are the intent's answer;
// `sendStatus` is send_status(requestId) read after a refusal (ignored when ok).
struct ReviewOutcome {
    enum Kind {
        Sent,      // broadcast: `txid` paid it
        NotSent,   // nothing went out: safe to pay again
        Uncertain  // it may have gone out: check before paying again (the wallet README's rule)
    };
    Kind kind;
    QString txid;
    QString why;
    // The send is still preparing or previewed: cancel_send it, as the wallet README asks on any
    // refusal, so it does not hold the backend's one send in flight.
    bool cancel = false;
};

ReviewOutcome afterReview(bool ok, const QJsonValue &txids, const QString &error, const QJsonObject &sendStatus);

// Why the wallet app did not do what it was asked, from an intent's `error`, as the end of a sentence.
QString walletProblem(const QString &error);

// Where a payment stands, from monero_attestation_module's evidence(txid).
struct Payment {
    QString error;      // why it could not be read; the rest is then unknown
    bool inBlock = false;
    qint64 height = 0;  // its Monero block
    int monero = 0;     // its confirmations on the Monero node
    int counted = 0;    // its confirmations on the attested chain: what the program counts
};
Payment paymentOf(bool answered, const QJsonObject &reply);

// What the person is told of it: two lines and why the second trails the first.
struct Progress {
    bool ready = false;  // the program would take the proof
    QString monero;      // "Block 1692 · 5 confirmations"
    QString counted;     // "2 of 3 · ready in about 1 min"
    QString hint;
};
// The heights above the attested tip whose headers say when the payment has `needed` confirmations (at most as many
// as monero_attestation_module's headers() takes). A relayer that catches up claims the lower ones first.
// `attestation` is its attestation() reply.
struct Heights { qint64 from, to; };
Heights heightsOf(const Payment &payment, int needed, const QJsonObject &attestation);
// `headers` is that module's reply for those heights (it or `attestation` may be empty: then no time is said), `now` ms.
Progress progressOf(const Payment &payment, int needed, const QString &network, const QJsonObject &attestation,
                    const QJsonObject &headers, qint64 now);

}  // namespace zxmrpay
