#pragma once

#include <QJsonObject>
#include <QString>

// What the backend decides when a person opens a vault (zxmr_ui_backend.cpp's openVault), with Qt
// Core alone so tests/backend/vault_logic_test.cpp runs it without the Logos SDK.
namespace zxmrvault {

// The order the view sends: { market, index, reserve, collateral (the collateral token's raw
// units, decimal), bondBps, feeBps, network (the bridge's), wallet (the reserve wallet's name) }.
struct Order {
    qulonglong market = 0;
    qulonglong index = 0;
    QString reserve;
    QString collateral;
    int bondBps = 0;
    int feeBps = 0;
    QString network;
    QString wallet;
};

// "" when `json` is a whole order, else what is wrong with it. `out` is set only then.
QString readOrder(const QString &json, Order *out);

// The deposit terms register_vault takes, as JSON.
QString termsJson(const Order &order);

// The wallets the person may choose a reserve from, as the view shows them: phi_monero_wallet_backend's
// wallet_status and list_wallets, and receive_info for the open wallet's primary address when the
// registry has none. Only wallets that can spend, on `network`.
//   { state: "ok" | "failed", error, open, wallets: [{ name, label, address, open }] }
// `open` is the open wallet's name, "" when none is. `address` is the wallet's primary address, ""
// when it is not known until the wallet is open.
QJsonObject reserveWallets(const QJsonObject &status, const QJsonObject &wallets, const QJsonObject &receiveInfo,
                           const QString &network);

// What monero.wallet.receive_address answered to the reserve's pick (`ok`, its `data` or its `error`),
// for a bridge on `network`:
//   { state: "ok" | "cancelled" | "failed", wallet, address, network, error }
// The reserve is a wallet's primary address (index 0: its spend key signs for it, and the deposits it
// is paid are scanned on it): a subaddress, or an address of another network, is refused in words.
QJsonObject reservePick(bool ok, const QJsonObject &data, const QString &error, const QString &network);

// Is `wallet` open and on `network`? "" if so, else why not.
QString openProblem(const QJsonObject &status, const QString &wallet, const QString &network);

// The primary address of `wallet` as the lists give it ("" if none).
QString primaryAddress(const QJsonObject &wallets, const QJsonObject &status, const QJsonObject &receiveInfo,
                       const QString &wallet);

// The XMR a wallet reports, for the Balances page: phi_monero_wallet_backend's balances(0), which is of
// the open wallet only.
//   { state: "ok" | "closed" | "busy" | "failed", wallet, balanceXmr, unlockedXmr, error }
// `closed`: `wallet` is not the open one, so its balance cannot be read.
QJsonObject reserveBalance(const QJsonObject &status, const QJsonObject &balances, const QString &wallet);

// Has `module` an automation grant on `wallet`, and is the grant in force (its wallet open)?
// phi_monero_wallet_backend's automation_status: { ok, grants: [{ wallet, module, scope, open, ... }] }.
struct GrantCheck {
    enum Kind { Open, NotOpen, None, Unavailable } kind = None;
    QString why;
};
GrantCheck grantOn(const QJsonObject &automation, const QString &module, const QString &wallet);

// zxmr_module's reply, a JSON string that may arrive encoded once more.
QJsonObject decodeReply(const QString &value);

// register_vault's outcome: did the program take it?
struct Registered {
    bool ok = false;
    QString error;
    // When it did not: whether the reserve wallet had signed (the step that failed is LEZ's), whether LEZ may have
    // taken the vault all the same, and zxmr_module's { kind, cause, text, technical } when nothing was sent.
    bool sending = false;
    bool unsure = false;
    QJsonObject refusal;
};
Registered afterRegister(bool answered, const QJsonObject &reply);

}  // namespace zxmrvault
