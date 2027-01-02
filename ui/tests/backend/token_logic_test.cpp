// Showing a market's zXMR in the LEZ App (src/token_logic.h): what `lez.tokens.watch` is asked, and what the page
// says of each answer.
#include <QtTest>

#include <QJsonDocument>

#include "token_logic.h"

using namespace zxmrtoken;

namespace {

const QString kNetwork = QStringLiteral("local");
const QString kDefinition = QStringLiteral("5f238b312814571bd90648320265180153341962aeea2fec41ac4148c2e4767a");

// What tst_zxmr.qml finds the view gives the backend for market 1 of the demo fixture.
QJsonObject record()
{
    return QJsonObject{{QStringLiteral("symbol"), QStringLiteral("zXMR-1")},
                       {QStringLiteral("definition"), kDefinition},
                       {QStringLiteral("tokenProgram"), QStringLiteral("401033b68c62ed0ab969b6101129b563384a388549da6ee5b06729cb02f33fda")},
                       {QStringLiteral("ataProgram"), QStringLiteral("8f1aced6779f1e13d7e49c65503d3290fa9d5290368e38d3fb084119a27d3c31")}};
}

QString json(const QJsonObject &o) { return QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact)); }

Token token()
{
    Token t;
    readToken(json(record()), &t);
    return t;
}

QString stateOf(const QJsonObject &o) { return o.value(QStringLiteral("state")).toString(); }
QString textOf(const QJsonObject &o) { return o.value(QStringLiteral("text")).toString(); }

QJsonObject refusal(const QString &error) { return answered(token(), kNetwork, false, {}, error); }

}  // namespace

class TokenLogicTest : public QObject {
    Q_OBJECT
private slots:
    void the_request_is_the_contracts() {
        Token t;
        QCOMPARE(readToken(json(record()), &t), QString());
        QCOMPARE(intent(), QStringLiteral("lez.tokens.watch"));
        QCOMPARE(json(params(t, kNetwork)),
                 QStringLiteral("{\"purpose\":\"Show zXMR-1, Monero bridged to LEZ by zXMR, with your accounts' tokens.\","
                                "\"token\":{\"chain\":\"lez:local\","
                                "\"decimals\":12,"
                                "\"definition\":\"5f238b312814571bd90648320265180153341962aeea2fec41ac4148c2e4767a\","
                                "\"holdingProgram\":\"8f1aced6779f1e13d7e49c65503d3290fa9d5290368e38d3fb084119a27d3c31\","
                                "\"program\":\"401033b68c62ed0ab969b6101129b563384a388549da6ee5b06729cb02f33fda\","
                                "\"schema\":\"lez.token.v1\","
                                "\"symbol\":\"zXMR-1\"}}"));
    }

    void a_record_missing_a_field_is_not_asked_about_data() {
        QTest::addColumn<QString>("field");
        for (const char *field : {"symbol", "definition", "tokenProgram", "ataProgram"}) QTest::newRow(field) << QString::fromLatin1(field);
    }
    void a_record_missing_a_field_is_not_asked_about() {
        QFETCH(QString, field);
        QJsonObject without = record(), null = record(), wrong = record();
        without.remove(field);
        null.insert(field, QJsonValue());
        wrong.insert(field, 7);
        for (const QJsonObject &bad : {without, null, wrong}) {
            Token t;
            const QString why = readToken(json(bad), &t);
            QVERIFY2(why.contains(QLatin1Char('(') + field + QLatin1Char(')')), qPrintable(why));
        }
    }

    void an_id_that_is_no_id_is_not_asked_about() {
        for (const QString &id : {kDefinition.left(62), QString(64, QLatin1Char('z')), QStringLiteral("7QPAeYTFMa5ECD24LLYpFTvC6Hbr3nPGC4qmh4AyPg8R")}) {
            QJsonObject bad = record();
            bad.insert(QStringLiteral("definition"), id);
            Token t;
            QVERIFY2(readToken(json(bad), &t).contains(QStringLiteral("(definition)")), qPrintable(id));
        }
        Token t;
        QVERIFY(!readToken(QStringLiteral("not json"), &t).isEmpty());
    }

    void each_state_names_its_token() {
        for (const QJsonObject &o : {asking(token()), failed(token(), QStringLiteral("why")), refusal(QStringLiteral("cancelled")),
                                     refusal(QStringLiteral("unavailable")), refusal(QStringLiteral("failed"))})
            QCOMPARE(o.value(QStringLiteral("definition")).toString(), kDefinition);
    }

    void it_waits_for_the_person_in_the_lez_app() {
        QCOMPARE(stateOf(asking(token())), QStringLiteral("asking"));
        QCOMPARE(textOf(asking(token())), QStringLiteral("Approve it in the LEZ App."));
    }

    void only_a_finished_answer_is_listed() {
        const QJsonObject done = answered(token(), kNetwork, true, QJsonObject{{QStringLiteral("state"), QStringLiteral("done")}}, QString());
        QCOMPARE(stateOf(done), QStringLiteral("listed"));
        QCOMPARE(textOf(done), QStringLiteral("The LEZ App lists zXMR-1, under each account that holds it."));
        QCOMPARE(stateOf(answered(token(), kNetwork, true, {}, QString())), QStringLiteral("failed"));
    }

    void the_persons_no_is_no_failure() {
        QCOMPARE(stateOf(refusal(QStringLiteral("cancelled"))), QStringLiteral("cancelled"));
        QCOMPARE(textOf(refusal(QStringLiteral("cancelled"))), QStringLiteral("Cancelled: the LEZ App was not told to show zXMR-1."));
    }

    void a_failure_says_its_reason() {
        for (const QString &error : {QStringLiteral("failed"), QStringLiteral("bad_request"), QStringLiteral("timeout"), QString()})
            QCOMPARE(stateOf(refusal(error)), QStringLiteral("failed"));
        QCOMPARE(textOf(refusal(QStringLiteral("failed"))),
                 QStringLiteral("The LEZ App could not list zXMR-1 (failed): it may be on another network than lez:local, or find no such token there."));
        QVERIFY(textOf(refusal(QStringLiteral("bad_request"))).contains(QStringLiteral("(bad_request)")));
        QVERIFY(textOf(refusal(QStringLiteral("timeout"))).contains(QStringLiteral("did not answer in time")));
    }

    void no_app_that_answers_says_what_to_do_instead() {
        for (const QString &error : {QStringLiteral("unavailable"), QStringLiteral("not_declared")}) {
            QCOMPARE(stateOf(refusal(error)), QStringLiteral("no_app"));
            QCOMPARE(textOf(refusal(error)),
                     QStringLiteral("The LEZ App is missing or too old to be asked. To add zXMR-1 to a wallet by hand, use its ids under Technical details."));
        }
    }
};

QTEST_GUILESS_MAIN(TokenLogicTest)
#include "token_logic_test.moc"
