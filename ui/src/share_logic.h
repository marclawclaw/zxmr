#pragma once

#include <QJsonObject>
#include <QString>

// Asking the Monero wallet app for an address to be paid at, by `monero.addresses.share` of the Monero
// profile of the draft LIP 601 (monero-wallet-intents.md): the request, and the receipt checked before
// its address is used. Qt Core alone: tests/backend/share_logic_test.cpp.
namespace zxmrshare {

// The intent.
QString intent();

// The CAIP-2 chain of zXMR's Monero network (mainnet, stagenet, testnet, regtest), "" for another: the
// first 32 hex characters of the genesis block hash; regtest, which starts from mainnet's genesis block,
// is "monero:regtest", as the wallet app names it.
QString chain(const QString &network);

// The intent's params: the envelope of action-intents.md with `purpose` and a monero.address.v1 effect for
// a new subaddress (`reuse` never), labelled `label` (cut to the 64 bytes the profile allows).
QJsonObject params(const QString &label, const QString &network);

// The wallet app's answer (`ok`, its `data` or its `error`) to the `effect` sent, for `addressJson`:
//   { state: "ok" | "cancelled" | "failed", address, note, isError }
// `address` is the bare Monero address, "" unless the receipt is done, its effect digest is that of the
// effect sent, the address is on the chain asked for and it is said to be fresh. `note` is the sentence
// to show.
QJsonObject answer(const QJsonObject &effect, const QString &network, bool ok, const QJsonObject &data, const QString &error);

// The state when zXMR does not know the bridge's Monero network, so asks nothing.
QJsonObject unknownNetwork();

}  // namespace zxmrshare
