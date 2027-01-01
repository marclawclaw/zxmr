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

// Before preparing: is a wallet open on the bridge's network, and if not, how to get one.
struct WalletChoice {
    enum Kind {
        Ready,         // a wallet is open (ready or syncing) on `network`
        Unlock,        // raise monero.wallet.unlock { wallet }
        Manage,        // none or several to choose from: raise monero.accounts.manage
        WrongNetwork,  // the open wallet is on another network
        Unavailable    // phi_monero_wallet_backend did not answer
    };
    Kind kind;
    QString wallet;  // the open one (Ready, WrongNetwork) or the one to unlock (Unlock)
    QString why;
};

// `status` is wallet_status()'s reply, `wallets` list_wallets()'s, `network` the bridge's
// (mainnet, stagenet, testnet or regtest, the wallet backend's names too). `preferred`, if not
// empty, is the wallet the person picked before.
WalletChoice chooseWallet(const QJsonObject &status, const QJsonObject &wallets, const QString &network,
                          const QString &preferred);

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

// How deep the attestation has a payment, from monero_attestation_module's evidence(txid).
struct Depth {
    bool ready = false;      // the proof can be sent
    int confirmations = -1;  // -1: in no Monero block yet, as far as the node knows
    QString why;             // why the node could not say; "" when there is nothing to say
};

// `reply` is evidence's { ok, result: { attested: { confirmations } | null } | error }, `needed` the
// market's confirmations. A module with no attestation configured says nothing of `attested`: the
// proof is then the only way to find out, so it is ready.
Depth depthOf(bool answered, const QJsonObject &reply, int needed);

ReviewOutcome afterReview(bool ok, const QJsonValue &txids, const QString &error, const QJsonObject &sendStatus);

}  // namespace zxmrpay
