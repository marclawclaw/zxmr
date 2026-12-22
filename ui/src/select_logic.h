#pragma once

#include <QJsonArray>
#include <QJsonObject>
#include <QString>
#include <QVariantList>

// Selecting a LEZ account for a role (curator, operator, oracle, user, relayer), by the draft LIP 601's
// intent `lez.accounts.select` (docs/identity/raw/lez-wallet-intents.md, on the envelope of
// action-intents.md). ONE code path takes the answer, whoever gives it:
//
//   * a LEZ wallet app that provides the intent: the backend raises it through intents_module, the
//     person chooses in the wallet, and the receipt's accounts are read by `readReceipt`;
//   * none provides it (LEZ App 1.5.0 offers only `lez.choose_deposit_account`, which does not fit: a
//     deposit address with its words about receiving from the Logos Blockchain, nothing for a network
//     with no deposit channel, and what is asked is ignored): the backend answers the same request itself
//     from lez_core's accounts (`answer`, the receipt's `accounts` in the same shape), the view lists
//     them, and the person's pick is `picked`, as the wallet's choice is. This fallback is to be deleted
//     once a wallet app provides the intent.
//
//   envelope: { purpose, effect }   effect: { schema: "lez.accounts.v1", chain: "lez:<reference>",
//                                              kinds: ["public"], count: "one" }
//   receipt:  { state: "done", effect, accounts: [{ ref, kind: "public", label? }], disclosed: [], refs: [] }
//
// `ref` of a public account is its CAIP-10 account, `<chain>:<base58 account id>`. The chain's reference
// is not settled by the LIP (its open question 1: what the node reports, a genesis hash?): the network's
// name stands for it. zXMR signs as public accounts only, so only public ones are asked for; a private one
// in an answer is ignored, with a note. The effect digest the LIP's rule 4 has a requester check is not
// (zXMR sends no `expect`, so nothing is bound to it), and `id` is not asked: a handle is never needed.
// Qt Core alone: tests/backend/select_logic_test.cpp.
namespace zxmrselect {

// The intent.
QString intent();

// CAIP-2 chain of `network` (regtest, testnet, ...): "lez:<network>".
QString chain(const QString &network);

// The effect: one public account.
QJsonObject request(const QString &network);

// The intent's params: the envelope of ACTION-INTENTS with `purpose` (the requester's words, at most 256
// characters) and the effect. `role` is curator, operator, oracle, user or relayer.
QJsonObject params(const QString &role, const QString &network);

// Whether the intent's answer says that nothing provides it: `unavailable`, or `not_declared` (this build
// does not list it in `uses`). Then, and only then, the fallback is used; a person's `cancelled`, or any other
// refusal, is the wallet's answer and is not asked around.
bool noProvider(bool ok, const QString &error);

// The fallback's answer, from lez_core's list_accounts rows (`{ account_id (hex), is_public, name?, label? }`):
// the receipt's `accounts`, public ones only, in the order the wallet lists them, at most `limit`, each
// `{ ref, kind, label }`. A row's own `label` or `name` (the labels lez_core keeps for it, see labelText) is the
// label; else the LEZ App's own default, "Account " and the first 4 characters of its base58 address. The hex
// of an id is never a label.
QJsonObject answer(const QString &network, const QVariantList &rows, int limit = 24);

// A receipt (or an `answer`, which is the same shape) read: its public accounts, each `{ ref, kind, label }`, or
// why it is refused. `one`: one account was asked for, so a receipt of more is refused (the wallet was to return only
// what the person picked, and zXMR cannot tell which of several that was). Refused too: a receipt that is
// not `done`, no `accounts` array, an entry that is no object or has no ref, a `kind` that is neither
// public nor private, a ref that is not a CAIP-10 account (`lez:<reference>:<base58 id of 32 bytes>`) or is
// another chain's, none public. A private account is ignored, said in `note`. An empty `label` is the LEZ
// App's default name. `fromWallet` false (the fallback's own answer) does not look for `state`.
struct Receipt {
    QJsonArray accounts;
    QString note;
    QString error;  // "" when read
};
Receipt readReceipt(const QString &network, const QJsonObject &data, bool one, bool fromWallet);

// Whether lez_core's list_accounts rows hold a public account of this id (hex): an account the wallet names that
// the module cannot sign as is not one to act as.
bool holds(const QVariantList &rows, const QString &hex);

// The base58 address of an account (64 hex characters), as the LEZ App shows it; "" for anything else.
QString address(const QString &hex);

// The labels lez_core keeps for one account (`get_all_labels_for_account`), as the LEZ App joins them
// into the account's name: "Faucet" or "Faucet, Main"; "" for none.
QString labelText(const QStringList &labels);

// The account (hex, 64 characters, lower case) a `ref` names, or "" when it is not a CAIP-10
// account of `network`'s chain nor a 64-character hex id.
QString accountOfRef(const QString &network, const QString &ref);

// The account (hex) a CAIP-10 `ref` names, strictly: only `<chain of network>:<base58 id>`. `error` says why not, in
// words ("" for none): malformed, or another chain's.
QString accountOfCaip10(const QString &network, const QString &ref, QString *error);

// The state of one selection, for `accountSelectJson`:
//   { role, state: "asking" | "choosing" | "ok" | "cancelled" | "failed", request?, accounts?,
//     account? (hex), ref?, kind?, label?, entry?, via?, note?, error }
// `asking`: the wallet is asked (via "wallet": it provides the intent and the person is choosing there), or
// zXMR reads its accounts (via "zxmr", the fallback). `choosing`: they are listed, waiting on the person (the
// fallback only). The refusals in words: no wallet open (an empty list), no public account.
// `ok`: `ref`, `kind`, `label` and `account` are the one picked, `entry` is `{ ref, kind, label }` (what the
// module stores with the role's choice) and `via` says who offered it.
QJsonObject asking(const QString &role, const QString &network, const QString &via = QStringLiteral("wallet"));
QJsonObject choosing(const QString &role, const QString &network, const QVariantList &rows, bool readFailed, const QString &error);
// The person picked `ref` out of what was offered (`offered`: the `accounts` array). `via` and `note` as above.
QJsonObject picked(const QString &role, const QString &network, const QJsonArray &offered, const QString &ref,
                   const QString &via = QStringLiteral("zxmr"), const QString &note = QString());
QJsonObject cancelled(const QString &role);

// The wallet's answer was an error: the person's `cancelled` is a cancelled selection; anything else failed, in words.
QJsonObject refused(const QString &role, const QString &error);
// The receipt was refused, or named an account the wallet does not hold: failed, in words.
QJsonObject failed(const QString &role, const QString &error);

}  // namespace zxmrselect
