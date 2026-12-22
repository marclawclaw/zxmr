#pragma once

#include <QJsonArray>
#include <QJsonObject>
#include <QString>
#include <QVariantList>

// Selecting a LEZ account for a role (curator, operator, oracle, user, relayer), the way the LEZ
// wallet is to be asked once it answers the draft LIP's `lez.accounts.select` intent. No LEZ wallet
// ships that intent yet, and the pinned wallet's `lez.choose_deposit_account` does not fit (it
// offers a deposit address with its words about receiving from the Logos Blockchain, answers
// nothing for a network with no deposit channel, and ignores what is asked), so the backend makes
// the same request and takes the same answer from lez_core's accounts, and the view lists them.
// When a wallet answers the intent, `request()` goes to it unchanged and `answer()` is its reply.
//
//   request: { schema: "lez.accounts.v1", chain: "lez:<reference>", kinds: ["public"], count: "one" }
//   answer:  { accounts: [{ ref, kind: "public", label }] }
//
// `ref` of a public account is its CAIP-10 account, `<chain>:<base58 account id>`. The chain's
// reference is not settled by the LIP (its open question 1): the network's name stands for it.
// Qt Core alone: tests/backend/select_logic_test.cpp.
namespace zxmrselect {

// CAIP-2 chain of `network` (regtest, testnet, ...): "lez:<network>".
QString chain(const QString &network);

// The request for one public account.
QJsonObject request(const QString &network);

// The answer, from lez_core's list_accounts rows (`{ account_id (hex), is_public, name?, label? }`): the
// public accounts only, in the order the wallet lists them, at most `limit`, each `{ ref, kind, label }`.
// A row's own `label` or `name` (the labels lez_core keeps for it, see labelText) is the label; else the
// LEZ App's own default, "Account " and the first 4 characters of its base58 address. The hex of an id
// is never a label.
QJsonObject answer(const QString &network, const QVariantList &rows, int limit = 24);

// The base58 address of an account (64 hex characters), as the LEZ App shows it; "" for anything else.
QString address(const QString &hex);

// The labels lez_core keeps for one account (`get_all_labels_for_account`), as the LEZ App joins them
// into the account's name: "Faucet" or "Faucet, Main"; "" for none.
QString labelText(const QStringList &labels);

// The account (hex, 64 characters, lower case) a `ref` names, or "" when it is not a CAIP-10
// account of `network`'s chain nor a 64-character hex id.
QString accountOfRef(const QString &network, const QString &ref);

// The state of one selection, for `accountSelectJson`:
//   { role, state: "asking" | "choosing" | "ok" | "cancelled" | "failed", request?, accounts?,
//     account?, ref?, error }
// `asking`: the wallet's accounts are being read. `choosing`: they are listed, waiting on the person.
// The refusals in words: no wallet open (an empty list), no public account.
QJsonObject asking(const QString &role, const QString &network);
QJsonObject choosing(const QString &role, const QString &network, const QVariantList &rows, bool readFailed, const QString &error);
// The person picked `ref` out of what was offered (`offered`: the `accounts` array's refs).
QJsonObject picked(const QString &role, const QString &network, const QJsonArray &offered, const QString &ref);
QJsonObject cancelled(const QString &role);

}  // namespace zxmrselect
