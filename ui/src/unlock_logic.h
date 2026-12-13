#pragma once

#include <QJsonObject>
#include <QSettings>
#include <QString>

// What the backend decides when a person unlocks the LEZ wallet from zXMR (zxmr_ui_backend.cpp's
// unlockLez), with Qt Core alone so tests/backend/unlock_logic_test.cpp runs it without the Logos SDK.
//
// The wallet is the LEZ Wallet app's: it keeps where its config and storage files are in
// QSettings("Logos", "ExecutionZoneWalletUI") (keys configPath, storagePath), and zXMR asks lez_core to
// open the wallet at those paths, as that app does. zXMR never creates, moves or forgets a wallet.
namespace zxmrunlock {

extern const char kOrganization[];
extern const char kApplication[];

struct Paths {
    QString config;
    QString storage;
};

// The paths the LEZ Wallet app saved, as local paths ("" for one it did not save).
Paths savedPaths(QSettings &settings);

// "" when both files are there to open, else why not: no wallet set up yet, or its files are gone.
QString problem(const Paths &paths);

// lez_core's open() error as a sentence for the person. 0 is success, "".
QString failure(qint64 error);

// The state the view reads (zxmr_ui.rep: unlockJson):
//   { state: "idle" | "working" | "ok" | "failed", error, saved, reason }
// `saved`: a wallet's files are there to open; `reason`: why not, "" when they are.
QJsonObject status(const QString &state, const QString &error, const Paths &paths);

}  // namespace zxmrunlock
