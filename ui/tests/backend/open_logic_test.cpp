// Opening the LEZ Wallet app from zXMR (src/open_logic.h): the request, its answers in words, and
// whether the wallet was unlocked.
#include <QtTest>

#include "open_logic.h"

using namespace zxmropen;

class OpenLogicTest : public QObject {
    Q_OBJECT
private slots:
    void asks_basecamp_to_launch_the_lez_wallet_app() {
        QCOMPARE(intent(), QStringLiteral("basecamp.apps.launch"));
        QCOMPARE(appName(), QStringLiteral("lez_wallet_ui"));
        QCOMPARE(params(), (QJsonObject{{QStringLiteral("app"), QStringLiteral("lez_wallet_ui")}}));
    }

    void the_request_is_asking_until_basecamp_answers() {
        QCOMPARE(asking().value(QStringLiteral("state")).toString(), QStringLiteral("asking"));
        QCOMPARE(answered(true, QString()).value(QStringLiteral("state")).toString(), QStringLiteral("ok"));
        QCOMPARE(answered(true, QString()).value(QStringLiteral("error")).toString(), QString());
    }

    void a_refusal_says_what_to_do_instead() {
        for (const QString &code : {QStringLiteral("not_declared"), QStringLiteral("unavailable"), QStringLiteral("timeout"),
                                    QStringLiteral("cancelled"), QStringLiteral("failed"), QString()}) {
            const QJsonObject r = answered(false, code);
            QCOMPARE(r.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
            QVERIFY2(r.value(QStringLiteral("error")).toString().contains(QStringLiteral("LEZ Wallet")), qPrintable(code));
        }
        QVERIFY(answered(false, QStringLiteral("unavailable")).value(QStringLiteral("error")).toString().endsWith(
            QStringLiteral("Open LEZ Wallet in the sidebar.")));
        // An unknown code is named, so a report says what happened.
        QVERIFY(answered(false, QStringLiteral("bad_request")).value(QStringLiteral("error")).toString().contains(QStringLiteral("bad_request")));
    }

    void the_wallet_is_unlocked_when_it_lists_accounts() {
        QVERIFY(!walletOpen({}));
        QVERIFY(walletOpen(QVariantList{QVariantMap{{QStringLiteral("account_id"), QStringLiteral("ab")}}}));
    }
};

QTEST_GUILESS_MAIN(OpenLogicTest)
#include "open_logic_test.moc"
