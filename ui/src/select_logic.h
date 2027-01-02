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
//                                              kinds: ["public"] or ["public", "private"], count: "one" }
//   receipt:  { state: "done", effect, accounts: [{ ref, kind, label? }], disclosed: [], refs: [] }
//
// `ref` of an account, public or private, is its CAIP-10 account, `<chain>:<base58 account id>`. The chain's reference
// is not settled by the LIP (its open question 1: what the node reports, a genesis hash?). The LEZ App's
// stands for it: the name of the LEZ network the wallet is on (testnet, devnet, local, custom), which
// `lezNetwork` reads from the wallet's sequencer as the LEZ App does. It is the LEZ network, not zXMR's
// Monero network: the LEZ App serves `lez:<its network>` and `lez:regtest` only as an alias of `local`.
// Everywhere below `network` is that LEZ network name. `kinds` is what the role
// can act as (`takesPrivate`): zXMR's own list shows the wallet's other accounts greyed, and a private one in a wallet's
// answer to a role that takes none is ignored, with a note. The effect digest the LIP's rule 4 has a requester check is not
// (zXMR sends no `expect`, so nothing is bound to it), and `id` is not asked: a handle is never needed.
// Qt Core alone: tests/backend/select_logic_test.cpp.
namespace zxmrselect {

// The intent.
QString intent();

// The name a selection of who to send to has in place of a role's: nothing signs as the account picked, and it may be
// someone else's.
QString recipientRole();

// The LEZ network the wallet is on, named as the LEZ App names it (its metadata.json's lez_networks and
// LEZWalletBackend::setSequencerAddr): `sequencerAddr` (lez_core's get_sequencer_addr, trailing slashes
// ignored) is testnet's or devnet's sequencer, else "local" for http://127.0.0.1:3040, else "custom". When it
// is not known (no wallet open, not read) the default for zXMR's Monero network: "local" on regtest, else "testnet".
QString lezNetwork(const QString &sequencerAddr, const QString &moneroNetwork);

// CAIP-2 chain of the LEZ network `network` (testnet, devnet, local, custom): "lez:<network>"; "lez:local" for none.
QString chain(const QString &network);

// Whether `role` can act as a private account (docs/private-accounts.md): a depositor's can, as zxmr_module's
// roles.rs takes_private says.
bool takesPrivate(const QString &role);

// The effect: one account, public, or of either kind with `privateToo`.
QJsonObject request(const QString &network, bool privateToo = false);

// The intent's params: the envelope of ACTION-INTENTS with `purpose` (the requester's words, at most 256
// characters) and the effect. `role` is curator, operator, oracle, user or relayer, or
// recipientRole().
QJsonObject params(const QString &role, const QString &network);

// Whether the intent's answer says that nothing provides it: `unavailable`, or `not_declared` (this build
// does not list it in `uses`).
bool noProvider(bool ok, const QString &error);

// Whether zXMR's own list is used instead: nothing provides the intent, or the wallet answered `failed` (it does not
// serve this chain, or cannot offer an account) or `bad_request`. The person's `cancelled` is final: no list opens,
// and nothing is asked around. `timeout` too is the wallet's answer, said, not asked around.
bool fallsBack(bool ok, const QString &error);

// The quiet line that goes with the own list when the wallet was asked and could not serve: "" when nothing
// provided the intent (nothing to say), else that the wallet could not offer an account for `chain`.
QString fallbackNote(const QString &error, const QString &chain);

// The fallback's answer, from lez_core's list_accounts rows (`{ account_id (hex), is_public, name?, label? }`):
// the receipt's `accounts`, the public ones then the private ones, in the order the wallet lists them, at most `limit`
// of each, each `{ ref, kind, label }`. Without `privateToo` the private ones are `unusable`, with why. A row's own `label` or `name` (the labels lez_core keeps for it, see labelText) is the
// label; else the LEZ App's own default, "Account " and the first 4 characters of its base58 address. The hex
// of an id is never a label. A row's `unusable` (withUnusable) goes with it: listed, greyed out, with why.
QJsonObject answer(const QString &network, const QVariantList &rows, int limit = 24, bool privateToo = false);

// A receipt (or an `answer`, which is the same shape) read: its public accounts, each `{ ref, kind, label }`, or
// why it is refused. `one`: one account was asked for, so a receipt of more is refused (the wallet was to return only
// what the person picked, and zXMR cannot tell which of several that was). Refused too: a receipt that is
// not `done`, no `accounts` array, an entry that is no object or has no ref, a `kind` that is neither
// public nor private, a ref that is not a CAIP-10 account (`lez:<reference>:<base58 id of 32 bytes>`) or is
// another chain's, none zXMR can use. Without `privateToo` a private account the wallet names is ignored, said in `note`. An empty `label` is the LEZ
// App's default name. `fromWallet` false (the fallback's own answer) does not look for `state`.
struct Receipt {
    QJsonArray accounts;
    QString note;
    QString error;  // "" when read
};
Receipt readReceipt(const QString &network, const QJsonObject &data, bool one, bool fromWallet, bool privateToo = false);

// The ids (hex) of the public accounts, and the rows with why zxmr_module says an account cannot sign (its
// unusable_accounts: `{ "<id>": why }`) as their `unusable`. Those come last: a wallet that deployed the programs
// holds dozens of their accounts, and `answer` offers only the first ones.
QStringList publicIds(const QVariantList &rows);
QVariantList withUnusable(const QVariantList &rows, const QJsonObject &why);

// Whether lez_core's list_accounts rows hold an account of this id (hex) and kind: an account the wallet names that
// the module cannot sign as is not one to act as.
bool holds(const QVariantList &rows, const QString &hex, bool isPrivate = false);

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
QJsonObject asking(const QString &role, const QString &network, const QString &via = QStringLiteral("wallet"),
                   const QString &note = QString());
// `readFailed`: lez_core's answer was an error with this `code` ("timeout": it did not answer, `kind` "timeout"; any other:
// `kind` "unread"); `error` then is the words, else the module's own for the code.
QJsonObject choosing(const QString &role, const QString &network, const QVariantList &rows, bool readFailed, const QString &error,
                     const QString &note = QString(), const QString &code = QString());
// The person picked `ref` out of what was offered (`offered`: the `accounts` array; not one that is `unusable`). `via` and `note` as above.
QJsonObject picked(const QString &role, const QString &network, const QJsonArray &offered, const QString &ref,
                   const QString &via = QStringLiteral("zxmr"), const QString &note = QString());
QJsonObject cancelled(const QString &role);

// The wallet's answer was an error: the person's `cancelled` is a cancelled selection; anything else failed, in words.
QJsonObject refused(const QString &role, const QString &error);
// The receipt was refused, or named an account the wallet does not hold: failed, in words.
//   failed: { role, via, state: "failed", kind, title, error, retry }
// `kind` says what failed and `title` is its headline: "timeout" (the LEZ wallet did not answer), "unread" (its accounts could
// not be read, any other error), "empty" (it was read: no account to choose from), else "refused" (the wallet's answer or
// the account it named is not usable). `error` is the one short line under it. `retry`: the read that failed can be
// read again in place (retryAccountSelect), without asking the wallet again.
QJsonObject failed(const QString &role, const QString &error, const QString &kind = QStringLiteral("refused"), bool retry = false);
// lez_core's accounts could not be read (`code`: its error code, "timeout" for no answer) while checking the account the
// wallet named: failed, in place to be read again.
QJsonObject unreadAccounts(const QString &role, const QString &code);
// The failed state while its read is made again: the same words and `kind`, and `retrying` true, so the view keeps
// what it shows and says only that it is reading.
QJsonObject retrying(const QJsonObject &failedState);
// Whether a selection in this state still needs the LEZ wallet: lez_core is kept free for it meanwhile (the node's own
// sends step aside). Not once it is cancelled, or failed with nothing to read again.
bool needsWallet(const QJsonObject &selection);
// The headline of a failure's `kind`.
QString titleOf(const QString &kind);

}  // namespace zxmrselect
