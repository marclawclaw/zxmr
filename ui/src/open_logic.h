#pragma once

#include <QJsonObject>
#include <QString>
#include <QVariantList>

// Opening the LEZ Wallet app from zXMR, and noticing that the wallet in it was unlocked. zXMR
// never opens the LEZ wallet itself and never holds its password: the person unlocks it in the
// LEZ Wallet app, which Basecamp brings forward on zXMR's request (the shell's
// `basecamp.apps.launch` intent, `{ "app": <name> }`, which zXMR's metadata declares in `uses`).
// Qt Core alone: tests/backend/open_logic_test.cpp.
namespace zxmropen {

// The app's name in Basecamp: lez_wallet_ui's metadata.json.
QString appName();

// The intent and its params.
QString intent();
QJsonObject params();

// How the request went, for `openLezJson`: { state: "asking" | "ok" | "failed", error }.
// `code` is intents_module's answer when it was refused (not_declared, unavailable, cancelled,
// bad_request, failed, timeout); the text says what to do instead.
QJsonObject asking();
QJsonObject answered(bool ok, const QString &code);

// lez_core's list_accounts answers an empty list while no wallet is unlocked: whether it is open.
bool walletOpen(const QVariantList &accounts);

}  // namespace zxmropen
