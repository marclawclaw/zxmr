// Every pair on the relay's allow-list (src/relay_logic.cpp) has a branch in the backend's
// dispatcher (src/zxmr_ui_backend.cpp, callModule). The dispatcher needs the Logos SDK's typed
// clients, so this reads its source: a pair allowed and not dispatched would be answered with
// "is allowed but not relayed" only when a person first used it.
#include <QFile>
#include <QRegularExpression>
#include <QtTest>

#include "relay_logic.h"

using namespace zxmrrelay;

class DispatchTest : public QObject {
    Q_OBJECT
private slots:
    void every_allowed_call_has_a_branch() {
        QFile file(QStringLiteral(BACKEND_SOURCE));
        QVERIFY2(file.open(QIODevice::ReadOnly), qPrintable(file.fileName()));
        const QString source = QString::fromUtf8(file.readAll());
        const QString marker = QStringLiteral("module == QStringLiteral(\"%1\")");

        QStringList missing;
        for (const Method &m : allowed()) {
            const int from = source.indexOf(marker.arg(m.module));
            if (from < 0) {
                missing << QStringLiteral("%1 (no section for the module)").arg(m.module + QLatin1Char('.') + m.method);
                continue;
            }
            // The module's section ends where the next module's begins.
            int to = source.size();
            for (const Method &other : allowed()) {
                if (other.module == m.module) continue;
                const int at = source.indexOf(marker.arg(other.module), from + 1);
                if (at >= 0 && at < to) to = at;
            }
            const QString section = source.mid(from, to - from);
            const QRegularExpression branch(QStringLiteral("method == QStringLiteral\\(\"%1\"\\)\\)\\s*\\{?\\s*return \\w+\\.%1AsyncResult\\(")
                                                .arg(QRegularExpression::escape(m.method)));
            if (!branch.match(section).hasMatch()) missing << m.module + QLatin1Char('.') + m.method;
        }
        QVERIFY2(missing.isEmpty(), qPrintable(QStringLiteral("allowed, but not dispatched: ") + missing.join(QStringLiteral(", "))));
    }
};

QTEST_GUILESS_MAIN(DispatchTest)
#include "dispatch_test.moc"
