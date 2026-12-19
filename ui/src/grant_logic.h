#pragma once

#include <QJsonObject>
#include <QString>

// Asking the Monero wallet app to let zxmr_module use the reserve wallet (monero.wallet.automate),
// and what each answer means, with Qt Core alone: tests/backend/grant_logic_test.cpp.
//
// Which scope: zxmr_module's duties on a reserve wallet are its view key, a transaction's key,
// the received outputs, the signed key images and a signature with the spend key (module/rust-lib
// wallet.rs, the `Wallet` seam). It sends no Monero: it never builds a payout, so it never needs
// `duties+payouts` (the operator pays each redemption from the wallet app, confirming it). The
// scope asked for is therefore `duties`, and the view says so before the click.
//
// Nothing here claims access the wallet backend's own `automation_status` does not show: after
// every answer, `ok` included, the status is read, and `granted` is what it shows.
namespace zxmrgrant {

// The module asked for.
QString module();
// The scope asked for: "duties".
QString scope();
// One line (at most 256 characters, no control character) that the wallet app shows as the requester's words.
QString purpose();

// The params of monero.wallet.automate for `wallet`.
QJsonObject request(const QString &wallet);

// The state of the grant, for `automateJson`:
//   { wallet, module, scope (asked), purpose, state, error, text, checked, canAsk, fallback, shown }
// state: "asking" | "granted" | "unconfirmed" | "declined" | "refused" | "failed" | "unknown_wallet".
//   asking       waiting on the person in the wallet app.
//   granted      the status shows the grant (`shown: { scope, open }`).
//   unconfirmed  the wallet app answered ok, the status does not show a grant: not counted.
//   declined     the person declined or dismissed it.
//   refused      bad_request: nothing was granted.
//   failed       anything else. `checked`: the status was read afterwards (true) or could not be (false);
//                `canAsk` is false until it is read, since a grant may have gone through.
//   unknown_wallet  no wallet of the wallet app is known to hold the reserve.
// `fallback`: this wallet app does not answer the intent: the view offers the manual path.
QJsonObject asking(const QString &wallet);

// The wallet app's answer (`ok`, its `data`, or its `error`), and the status read afterwards
// (`statusRead` false when it could not be: `status` is then ignored).
QJsonObject outcome(const QString &wallet, bool ok, const QJsonObject &data, const QString &error, bool statusRead,
                    const QJsonObject &status);

// The status read again, after a failure or an unconfirmed answer (or the person asked to check).
QJsonObject checked(const QString &wallet, bool statusRead, const QJsonObject &status);

// Whether the status is one that was read: { ok != false, not empty }.
bool statusUsable(const QJsonObject &status);

// The wallet whose primary address is `address`, among reserveWallets' `wallets`, else "".
QString walletOfReserve(const QJsonObject &reserves, const QString &address);

// The state when the reserve's wallet is not known: `address` is its reserve address.
QJsonObject unknownWallet(const QString &address);

}  // namespace zxmrgrant
