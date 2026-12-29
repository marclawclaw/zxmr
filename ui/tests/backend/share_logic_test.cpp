// The effect digest (src/effect_logic.*) and asking the wallet app for an address to be paid at
// (src/share_logic.*). The digests are fixed vectors, computed apart from this code, and the wallet
// app's tests hold the same.
#include <QtTest>

#include <QJsonDocument>

#include "effect_logic.h"
#include "share_logic.h"

using namespace zxmrshare;

namespace {
QJsonObject obj(const char *json) { return QJsonDocument::fromJson(json).object(); }

QJsonObject receipt(const QJsonObject &effect)
{
    return QJsonObject{{"state", "done"}, {"effect", zxmreffect::digest(intent(), effect)}, {"disclosed", QJsonArray()},
                       {"refs", QJsonArray()}, {"address", "monero:regtest:8NEW"}, {"fresh", true}, {"uri", "monero:8NEW"}};
}
}

class ShareLogicTest : public QObject {
    Q_OBJECT
private slots:
    void the_effect_digest_is_over_dcbor()
    {
        QCOMPARE(zxmreffect::digest(intent(), obj(R"({"schema":"monero.address.v1","chain":"monero:418015bb9ae982a1975da7d79277c270"})")),
                 QStringLiteral("364f253e222b89b207f3b404c690b5c08de4d43c5204ab71dfd82dd9202bc2b4"));
        QCOMPARE(zxmreffect::digest(intent(), obj(R"({"reuse":"never","label":"zXMR redemption","chain":"monero:regtest","schema":"monero.address.v1"})")),
                 QStringLiteral("beee432df47c5f3833eb4da192ab3959db9cf60adb1b8bb87fe5fdde648f0509"));
        QCOMPARE(zxmreffect::digest("lez.accounts.select", obj(R"({"schema":"lez.accounts.v1","chain":"lez:local","kinds":["public"],"count":"one"})")),
                 QStringLiteral("762b2cc41faab3be5015688630f832b0b5f3f5e742445d10d97097fac2346f7d"));
        QCOMPARE(zxmreffect::digest(intent(), obj(R"({"account":0.5})")), QString());
    }

    void the_request_is_the_profiles_and_asks_for_a_new_address()
    {
        const QJsonObject p = params("zXMR redemption", "regtest");
        QCOMPARE(p.keys(), (QStringList{"effect", "purpose"}));
        QCOMPARE(p.value("effect").toObject(),
                 obj(R"({"schema":"monero.address.v1","chain":"monero:regtest","label":"zXMR redemption","reuse":"never"})"));
        QCOMPARE(chain("mainnet"), QStringLiteral("monero:418015bb9ae982a1975da7d79277c270"));
        QCOMPARE(chain("testnet"), QStringLiteral("monero:48ca7cd3c8de5b6a4d53d2861fbdaedc"));
        QCOMPARE(chain("stagenet"), QStringLiteral("monero:76ee3cc98646292206cd3e86f74d88b4"));
        QCOMPARE(chain(""), QString());
        QVERIFY(params(QString(80, 'a'), "regtest").value("effect").toObject().value("label").toString().size() == 64);
    }

    void the_address_is_used_only_from_a_receipt_for_this_request()
    {
        const QJsonObject effect = params("zXMR redemption", "regtest").value("effect").toObject();
        const QJsonObject ok = answer(effect, "regtest", true, receipt(effect), {});
        QCOMPARE(ok.value("state").toString(), QStringLiteral("ok"));
        QCOMPARE(ok.value("address").toString(), QStringLiteral("8NEW"));
        QCOMPARE(ok.value("isError").toBool(), false);

        const auto refused = [&effect](const char *key, const QJsonValue &value) {
            QJsonObject r = receipt(effect);
            r.insert(key, value);
            const QJsonObject a = answer(effect, "regtest", true, r, {});
            return a.value("state").toString() == "failed" && a.value("address").toString().isEmpty() && a.value("isError").toBool();
        };
        QVERIFY(refused("state", "submitted"));
        QVERIFY(refused("effect", QString(64, 'a')));
        QVERIFY(refused("address", "monero:418015bb9ae982a1975da7d79277c270:4MAIN"));
        QVERIFY(refused("address", "8NEW"));
        QVERIFY(refused("address", "monero:regtest:"));
        QVERIFY(refused("fresh", false));
    }

    void declined_and_failed_say_so()
    {
        const QJsonObject effect = params("x", "regtest").value("effect").toObject();
        const QJsonObject c = answer(effect, "regtest", false, {}, "cancelled");
        QCOMPARE(c.value("state").toString(), QStringLiteral("cancelled"));
        QCOMPARE(c.value("note").toString(), QStringLiteral("Declined in the Monero wallet app."));
        const QJsonObject f = answer(effect, "regtest", false, {}, "unavailable");
        QCOMPARE(f.value("note").toString(), QStringLiteral("The Monero wallet app did not give an address (unavailable)."));
        QCOMPARE(unknownNetwork().value("state").toString(), QStringLiteral("failed"));
    }
};

QTEST_GUILESS_MAIN(ShareLogicTest)
#include "share_logic_test.moc"
