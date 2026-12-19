// Selecting a LEZ account for a role (src/select_logic.h): the request and answer are the draft
// LIP's `lez.accounts.select`, built from lez_core's accounts.
#include <QtTest>

#include "select_logic.h"

using namespace zxmrselect;

namespace {
QVariantMap row(const QString &id, bool isPublic, const QString &label = QString()) {
    QVariantMap m{{QStringLiteral("account_id"), id}, {QStringLiteral("is_public"), isPublic}};
    if (!label.isEmpty()) m.insert(QStringLiteral("label"), label);
    return m;
}
const QString kA = QStringLiteral("2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0");
const QString kB = QStringLiteral("97dfd460abff6c41dd15d920eec9aba883d3756c6c1a165c0a72f2f90d4fa77f");
}  // namespace

class SelectLogicTest : public QObject {
    Q_OBJECT
private slots:
    void the_request_is_one_public_account_of_the_chain() {
        QCOMPARE(request(QStringLiteral("regtest")),
                 (QJsonObject{{QStringLiteral("schema"), QStringLiteral("lez.accounts.v1")},
                              {QStringLiteral("chain"), QStringLiteral("lez:regtest")},
                              {QStringLiteral("kinds"), QJsonArray{QStringLiteral("public")}},
                              {QStringLiteral("count"), QStringLiteral("one")}}));
        QCOMPARE(chain(QStringLiteral(" Testnet ")), QStringLiteral("lez:testnet"));
        QCOMPARE(chain(QString()), QStringLiteral("lez:regtest"));
    }

    void the_answer_lists_public_accounts_as_caip10_refs_with_labels() {
        const QJsonArray accounts = answer(QStringLiteral("regtest"), {row(kA, true), row(kB, true, QStringLiteral("Main")), row(QStringLiteral("11").repeated(32), false)})
                                        .value(QStringLiteral("accounts")).toArray();
        QCOMPARE(accounts.size(), 2);
        const QJsonObject first = accounts.at(0).toObject();
        QCOMPARE(first.value(QStringLiteral("kind")).toString(), QStringLiteral("public"));
        QVERIFY(first.value(QStringLiteral("ref")).toString().startsWith(QStringLiteral("lez:regtest:")));
        QCOMPARE(first.value(QStringLiteral("label")).toString(), QStringLiteral("Account 2744…b2e0"));
        QCOMPARE(accounts.at(1).toObject().value(QStringLiteral("label")).toString(), QStringLiteral("Main"));
        // A malformed id is no account.
        QCOMPARE(answer(QStringLiteral("regtest"), {row(QStringLiteral("zz"), true)}).value(QStringLiteral("accounts")).toArray().size(), 0);
    }

    void at_most_the_limit_are_offered() {
        QVariantList rows;
        for (int i = 0; i < 30; ++i) rows << row(QString::number(1000 + i).repeated(16).left(64), true);
        QCOMPARE(answer(QStringLiteral("regtest"), rows).value(QStringLiteral("accounts")).toArray().size(), 24);
        QCOMPARE(answer(QStringLiteral("regtest"), rows, 5).value(QStringLiteral("accounts")).toArray().size(), 5);
    }

    void a_ref_gives_the_account_back_and_a_wrong_chain_gives_none() {
        for (const QString &net : {QStringLiteral("regtest"), QStringLiteral("testnet")}) {
            for (const QString &id : {kA, kB, QStringLiteral("00").repeated(32), QStringLiteral("00").repeated(3) + QStringLiteral("ff").repeated(29)}) {
                const QString ref = answer(net, {row(id, true)}).value(QStringLiteral("accounts")).toArray().at(0).toObject().value(QStringLiteral("ref")).toString();
                QCOMPARE(accountOfRef(net, ref), id);
            }
        }
        const QString ref = answer(QStringLiteral("regtest"), {row(kA, true)}).value(QStringLiteral("accounts")).toArray().at(0).toObject().value(QStringLiteral("ref")).toString();
        QCOMPARE(accountOfRef(QStringLiteral("testnet"), ref), QString());
        QCOMPARE(accountOfRef(QStringLiteral("regtest"), QStringLiteral("lez:regtest:0OIl")), QString());
        QCOMPARE(accountOfRef(QStringLiteral("regtest"), QStringLiteral("lez:regtest:2")), QString());
        QCOMPARE(accountOfRef(QStringLiteral("regtest"), QString()), QString());
        // A bare 64-character id is taken too, and read in lower case.
        QCOMPARE(accountOfRef(QStringLiteral("regtest"), kA.toUpper()), kA);
    }

    void the_known_base58_of_an_id_is_the_one_the_chain_uses() {
        const QString ref = answer(QStringLiteral("regtest"), {row(QStringLiteral("00").repeated(32), true)})
                                .value(QStringLiteral("accounts")).toArray().at(0).toObject().value(QStringLiteral("ref")).toString();
        // 32 zero bytes are 32 leading ones.
        QCOMPARE(ref, QStringLiteral("lez:regtest:") + QString(32, QLatin1Char('1')));
    }

    void an_empty_or_unreadable_wallet_says_what_to_do() {
        const QJsonObject locked = choosing(QStringLiteral("curator"), QStringLiteral("regtest"), {}, false, QString());
        QCOMPARE(locked.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QVERIFY(locked.value(QStringLiteral("error")).toString().contains(QStringLiteral("unlock it in the LEZ Wallet app")));
        const QJsonObject onlyPrivate = choosing(QStringLiteral("curator"), QStringLiteral("regtest"), {row(kA, false)}, false, QString());
        QCOMPARE(onlyPrivate.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QVERIFY(onlyPrivate.value(QStringLiteral("error")).toString().contains(QStringLiteral("no public account")));
        const QJsonObject broken = choosing(QStringLiteral("curator"), QStringLiteral("regtest"), {}, true, QStringLiteral("lez_core timed out"));
        QCOMPARE(broken.value(QStringLiteral("error")).toString(), QStringLiteral("lez_core timed out"));
        const QJsonObject ok = choosing(QStringLiteral("oracle"), QStringLiteral("regtest"), {row(kA, true)}, false, QString());
        QCOMPARE(ok.value(QStringLiteral("state")).toString(), QStringLiteral("choosing"));
        QCOMPARE(ok.value(QStringLiteral("role")).toString(), QStringLiteral("oracle"));
        QCOMPARE(ok.value(QStringLiteral("request")).toObject(), request(QStringLiteral("regtest")));
    }

    void only_an_offered_account_can_be_picked() {
        const QJsonArray offered = answer(QStringLiteral("regtest"), {row(kA, true)}).value(QStringLiteral("accounts")).toArray();
        const QString ref = offered.at(0).toObject().value(QStringLiteral("ref")).toString();
        const QJsonObject ok = picked(QStringLiteral("user"), QStringLiteral("regtest"), offered, ref);
        QCOMPARE(ok.value(QStringLiteral("state")).toString(), QStringLiteral("ok"));
        QCOMPARE(ok.value(QStringLiteral("account")).toString(), kA);
        QCOMPARE(ok.value(QStringLiteral("role")).toString(), QStringLiteral("user"));
        // One the wallet did not offer, even a real account.
        QCOMPARE(picked(QStringLiteral("user"), QStringLiteral("regtest"), offered, kB).value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QCOMPARE(picked(QStringLiteral("user"), QStringLiteral("regtest"), {}, ref).value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
    }

    void asking_and_cancelled_carry_the_role() {
        QCOMPARE(asking(QStringLiteral("operator"), QStringLiteral("regtest")).value(QStringLiteral("state")).toString(), QStringLiteral("asking"));
        QCOMPARE(cancelled(QStringLiteral("operator")).value(QStringLiteral("role")).toString(), QStringLiteral("operator"));
    }
};

QTEST_APPLESS_MAIN(SelectLogicTest)
#include "select_logic_test.moc"
