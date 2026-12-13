#include "unlock_logic.h"

#include <QFileInfo>
#include <QUrl>

namespace zxmrunlock {

const char kOrganization[] = "Logos";
const char kApplication[] = "ExecutionZoneWalletUI";

namespace {

QString local(const QString &path) {
    const QString p = path.trimmed();
    return p.startsWith(QStringLiteral("file:")) ? QUrl(p).toLocalFile() : p;
}

// wallet_ffi_open: the storage did not decrypt (wrong password, or a damaged file).
constexpr qint64 kWrongPassword = 25;

}  // namespace

Paths savedPaths(QSettings &settings) {
    return {local(settings.value(QStringLiteral("configPath")).toString()),
            local(settings.value(QStringLiteral("storagePath")).toString())};
}

QString problem(const Paths &paths) {
    if (paths.config.isEmpty() || paths.storage.isEmpty())
        return QStringLiteral("No LEZ wallet set up yet: create one in the LEZ Wallet app");
    if (!QFileInfo::exists(paths.config) || !QFileInfo::exists(paths.storage))
        return QStringLiteral("The LEZ wallet's files are gone: set it up again in the LEZ Wallet app");
    return {};
}

QString failure(qint64 error) {
    if (error == 0) return {};
    if (error == kWrongPassword) return QStringLiteral("Wrong password, or the wallet file is damaged");
    return QStringLiteral("Couldn't unlock (error %1)").arg(error);
}

QJsonObject status(const QString &state, const QString &error, const Paths &paths) {
    const QString why = problem(paths);
    return {{QStringLiteral("state"), state},
            {QStringLiteral("error"), error},
            {QStringLiteral("saved"), why.isEmpty()},
            {QStringLiteral("reason"), why}};
}

}  // namespace zxmrunlock
