// What the backend decides when a person unlocks the LEZ wallet (src/unlock_logic.h).
#include <QFile>
#include <QSettings>
#include <QTemporaryDir>
#include <QtTest>

#include "unlock_logic.h"

using namespace zxmrunlock;

class UnlockLogicTest : public QObject {
    Q_OBJECT
private slots:
    void the_paths_are_the_lez_wallet_apps_keys() {
        QTemporaryDir dir;
        QSettings s(dir.filePath(QStringLiteral("app.conf")), QSettings::IniFormat);
        QCOMPARE(savedPaths(s).config, QString());
        s.setValue(QStringLiteral("configPath"), QStringLiteral("/w/wallet_config.json"));
        s.setValue(QStringLiteral("storagePath"), QStringLiteral("file:///w/storage.json"));
        const Paths p = savedPaths(s);
        QCOMPARE(p.config, QStringLiteral("/w/wallet_config.json"));
        QCOMPARE(p.storage, QStringLiteral("/w/storage.json"));
        QCOMPARE(QString::fromLatin1(kOrganization), QStringLiteral("Logos"));
        QCOMPARE(QString::fromLatin1(kApplication), QStringLiteral("ExecutionZoneWalletUI"));
    }

    void no_saved_wallet_says_where_to_make_one() {
        QCOMPARE(problem({}), QStringLiteral("No LEZ wallet set up yet: create one in the LEZ Wallet app"));
        QCOMPARE(problem({QStringLiteral("/a"), QString()}), problem({}));
        const QJsonObject s = status(QStringLiteral("idle"), QString(), {});
        QCOMPARE(s.value(QStringLiteral("saved")).toBool(), false);
        QCOMPARE(s.value(QStringLiteral("reason")).toString(), problem({}));
    }

    void files_that_are_gone_are_not_a_wallet() {
        QTemporaryDir dir;
        const QString config = dir.filePath(QStringLiteral("wallet_config.json"));
        const QString storage = dir.filePath(QStringLiteral("storage.json"));
        QVERIFY(problem({config, storage}).contains(QStringLiteral("files are gone")));
        for (const QString &f : {config, storage}) {
            QFile file(f);
            QVERIFY(file.open(QIODevice::WriteOnly));
        }
        QCOMPARE(problem({config, storage}), QString());
        const QJsonObject s = status(QStringLiteral("idle"), QString(), {config, storage});
        QCOMPARE(s.value(QStringLiteral("saved")).toBool(), true);
        QCOMPARE(s.value(QStringLiteral("reason")).toString(), QString());
    }

    void a_failed_open_is_a_plain_sentence() {
        QCOMPARE(failure(0), QString());
        QCOMPARE(failure(25), QStringLiteral("Wrong password, or the wallet file is damaged"));
        QCOMPARE(failure(99), QStringLiteral("Couldn't unlock (error 99)"));
        QCOMPARE(failure(5), QStringLiteral("Couldn't unlock (error 5)"));
    }
};

QTEST_GUILESS_MAIN(UnlockLogicTest)
#include "unlock_logic_test.moc"
