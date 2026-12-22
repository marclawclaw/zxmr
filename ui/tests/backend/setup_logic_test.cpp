// What the top of a role's page asks next (src/setup_logic.h): the state table, state by state, and
// the answers the QML tests read (tests/fixtures/setup_states.json) are what this code says.
// ZXMR_SETUP_WRITE=1 rewrites that file's answers from the facts it lists.
#include <QtTest>

#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>

#include "setup_logic.h"

using namespace zxmrsetup;

namespace {

QJsonObject facts(const QString &role, const QString &wallet, const QString &choice, const QJsonObject &more = {})
{
    QJsonObject f{{QStringLiteral("role"), role},     {QStringLiteral("wallet"), wallet},   {QStringLiteral("choice"), choice},
                  {QStringLiteral("listed"), QStringLiteral("unknown")}, {QStringLiteral("access"), QStringLiteral("unknown")},
                  {QStringLiteral("online"), true},   {QStringLiteral("busy"), false},     {QStringLiteral("reading"), false}, {QStringLiteral("opening"), false},
                  {QStringLiteral("renewing"), false}};
    for (auto it = more.begin(); it != more.end(); ++it) f.insert(it.key(), it.value());
    return f;
}

QString step(const QJsonObject &f) { return describe(f).value(QStringLiteral("step")).toString(); }
QString id(const QJsonObject &v, const char *button) { return v.value(QLatin1String(button)).toObject().value(QStringLiteral("id")).toString(); }
bool enabled(const QJsonObject &v, const char *button) { return v.value(QLatin1String(button)).toObject().value(QStringLiteral("enabled")).toBool(); }
QString reason(const QJsonObject &v, const char *button) { return v.value(QLatin1String(button)).toObject().value(QStringLiteral("reason")).toString(); }

const QStringList kRoles{QStringLiteral("curator"), QStringLiteral("operator"), QStringLiteral("oracle"), QStringLiteral("user"), QStringLiteral("relayer")};

}  // namespace

class SetupLogicTest : public QObject {
    Q_OBJECT
private slots:
    // Wallet locked, whatever the account: unlock first. Nothing can be listed or signed from a locked wallet.
    void a_locked_wallet_comes_first_with_or_without_an_account() {
        for (const QString &role : kRoles)
            for (const QString &choice : {QStringLiteral("none"), QStringLiteral("chosen")}) {
                const QJsonObject v = describe(facts(role, QStringLiteral("locked"), choice));
                QCOMPARE(v.value(QStringLiteral("step")).toString(), QStringLiteral("unlock"));
                QCOMPARE(id(v, "primary"), QStringLiteral("openLez"));
                QCOMPARE(id(v, "secondary"), QStringLiteral("recheck"));
                QVERIFY(enabled(v, "primary") && enabled(v, "secondary"));
                // Select / Change is greyed, with the reason, not hidden.
                QVERIFY(!v.value(QStringLiteral("change")).toObject().value(QStringLiteral("enabled")).toBool());
                QCOMPARE(v.value(QStringLiteral("change")).toObject().value(QStringLiteral("reason")).toString(), QStringLiteral("locked"));
            }
    }

    // A remembered choice is a choice: locked, it is not "none". The step says unlock, the account stays.
    void a_remembered_account_is_never_taken_for_none_while_locked() {
        QCOMPARE(step(facts(QStringLiteral("relayer"), QStringLiteral("locked"), QStringLiteral("chosen"))), QStringLiteral("unlock"));
        QCOMPARE(step(facts(QStringLiteral("relayer"), QStringLiteral("locked"), QStringLiteral("none"))), QStringLiteral("unlock"));
        // Not read yet and unreadable are neither: the step says it cannot tell.
        QCOMPARE(step(facts(QStringLiteral("relayer"), QStringLiteral("locked"), QStringLiteral("unknown"))), QStringLiteral("reading"));
        QCOMPARE(step(facts(QStringLiteral("relayer"), QStringLiteral("locked"), QStringLiteral("unreadable"))), QStringLiteral("unreadable"));
        QCOMPARE(step(facts(QStringLiteral("relayer"), QStringLiteral("open"), QStringLiteral("unreadable"))), QStringLiteral("unreadable"));
    }

    void an_account_that_cannot_be_read_is_rechecked_not_selected() {
        for (const QString &role : kRoles) {
            const QJsonObject v = describe(facts(role, QStringLiteral("open"), QStringLiteral("unreadable")));
            QCOMPARE(v.value(QStringLiteral("step")).toString(), QStringLiteral("unreadable"));
            QCOMPARE(id(v, "primary"), QStringLiteral("recheck"));
            QVERIFY(!v.value(QStringLiteral("change")).toObject().value(QStringLiteral("enabled")).toBool());
            QVERIFY(!v.value(QStringLiteral("hot")).toBool());
        }
    }

    void nothing_is_said_until_both_are_read() {
        for (const QString &role : kRoles) {
            QCOMPARE(step(facts(role, QStringLiteral("unknown"), QStringLiteral("none"))), QStringLiteral("reading"));
            QCOMPARE(step(facts(role, QStringLiteral("open"), QStringLiteral("unknown"))), QStringLiteral("reading"));
            QCOMPARE(step(facts(role, QStringLiteral("unknown"), QStringLiteral("chosen"))), QStringLiteral("reading"));
            const QJsonObject v = describe(facts(role, QStringLiteral("unknown"), QStringLiteral("none")));
            QCOMPARE(id(v, "primary"), QString());
            QCOMPARE(v.value(QStringLiteral("change")).toObject().value(QStringLiteral("reason")).toString(), QStringLiteral("reading"));
        }
    }

    // Unlocked, nothing chosen: select, the one next step. Nothing is preselected (no account in the facts).
    void an_open_wallet_with_no_account_asks_to_select_one() {
        for (const QString &role : kRoles) {
            const QJsonObject v = describe(facts(role, QStringLiteral("open"), QStringLiteral("none")));
            QCOMPARE(v.value(QStringLiteral("step")).toString(), QStringLiteral("select"));
            QCOMPARE(id(v, "primary"), QStringLiteral("select"));
            QVERIFY(enabled(v, "primary"));
            QCOMPARE(id(v, "secondary"), QString());
            QVERIFY(!v.value(QStringLiteral("hot")).toBool());
            QVERIFY(v.value(QStringLiteral("change")).toObject().value(QStringLiteral("enabled")).toBool());
        }
    }

    void select_is_greyed_with_a_reason_while_busy_or_offline() {
        QJsonObject v = describe(facts(QStringLiteral("user"), QStringLiteral("open"), QStringLiteral("none"), {{QStringLiteral("busy"), true}}));
        QVERIFY(!enabled(v, "primary"));
        QCOMPARE(reason(v, "primary"), QStringLiteral("busy"));
        v = describe(facts(QStringLiteral("user"), QStringLiteral("open"), QStringLiteral("none"), {{QStringLiteral("online"), false}}));
        QVERIFY(!enabled(v, "primary"));
        QCOMPARE(reason(v, "primary"), QStringLiteral("offline"));
        QCOMPARE(id(v, "primary"), QStringLiteral("select"));
    }

    void opening_the_lez_app_greys_the_button_and_says_so() {
        QJsonObject v = describe(facts(QStringLiteral("curator"), QStringLiteral("locked"), QStringLiteral("none"), {{QStringLiteral("opening"), true}}));
        QVERIFY(!enabled(v, "primary"));
        QCOMPARE(reason(v, "primary"), QStringLiteral("opening"));
        v = describe(facts(QStringLiteral("curator"), QStringLiteral("locked"), QStringLiteral("none"), {{QStringLiteral("online"), false}}));
        QCOMPARE(reason(v, "primary"), QStringLiteral("offline"));
        // Check again is greyed while a read is under way.
        v = describe(facts(QStringLiteral("curator"), QStringLiteral("locked"), QStringLiteral("none"), {{QStringLiteral("reading"), true}}));
        QVERIFY(!enabled(v, "secondary"));
        QCOMPARE(reason(v, "secondary"), QStringLiteral("reading"));
        QVERIFY(enabled(v, "primary"));
        v = describe(facts(QStringLiteral("curator"), QStringLiteral("open"), QStringLiteral("unreadable"), {{QStringLiteral("reading"), true}}));
        QVERIFY(!enabled(v, "primary"));
        QCOMPARE(id(v, "primary"), QStringLiteral("recheck"));
    }

    // Unlocked, chosen, nothing needs the person: the block collapses to the quiet line.
    void an_open_wallet_with_an_account_is_ready() {
        for (const QString &role : kRoles) {
            const QJsonObject v = describe(facts(role, QStringLiteral("open"), QStringLiteral("chosen")));
            QCOMPARE(v.value(QStringLiteral("step")).toString(), QStringLiteral("ready"));
            QCOMPARE(id(v, "primary"), QString());
            QVERIFY(v.value(QStringLiteral("change")).toObject().value(QStringLiteral("enabled")).toBool());
        }
    }

    void a_chosen_account_the_open_wallet_does_not_list_is_to_be_replaced() {
        const QJsonObject v = describe(facts(QStringLiteral("user"), QStringLiteral("open"), QStringLiteral("chosen"), {{QStringLiteral("listed"), QStringLiteral("no")}}));
        QCOMPARE(v.value(QStringLiteral("step")).toString(), QStringLiteral("unlisted"));
        QCOMPARE(id(v, "primary"), QStringLiteral("select"));
        QCOMPARE(id(v, "secondary"), QStringLiteral("openLez"));
        // Listed, or not known: nothing to say.
        for (const QString &l : {QStringLiteral("yes"), QStringLiteral("unknown")})
            QCOMPARE(step(facts(QStringLiteral("user"), QStringLiteral("open"), QStringLiteral("chosen"), {{QStringLiteral("listed"), l}})), QStringLiteral("ready"));
        // Locked, the list is the wallet's to give: the unlock comes first.
        QCOMPARE(step(facts(QStringLiteral("user"), QStringLiteral("locked"), QStringLiteral("chosen"), {{QStringLiteral("listed"), QStringLiteral("no")}})), QStringLiteral("unlock"));
    }

    // The node's access to the reserve: after the wallet and the account, and only when it needs the person.
    void the_reserve_access_is_the_step_after_the_account() {
        for (const QString &role : {QStringLiteral("operator"), QStringLiteral("relayer"), QStringLiteral("curator"), QStringLiteral("oracle")})
            for (const QString &a : {QStringLiteral("soon"), QStringLiteral("urgent"), QStringLiteral("expired")}) {
                const QJsonObject open = facts(role, QStringLiteral("open"), QStringLiteral("chosen"), {{QStringLiteral("access"), a}});
                QCOMPARE(step(open), QStringLiteral("authorise"));
                // Earlier steps come first; the access is then said in the quiet line.
                for (const QString &wallet : {QStringLiteral("locked")}) {
                    QJsonObject f = open;
                    f.insert(QStringLiteral("wallet"), wallet);
                    const QJsonObject v = describe(f);
                    QCOMPARE(v.value(QStringLiteral("step")).toString(), QStringLiteral("unlock"));
                    QCOMPARE(v.value(QStringLiteral("access")).toString(), a);
                }
                QJsonObject none = open;
                none.insert(QStringLiteral("choice"), QStringLiteral("none"));
                QCOMPARE(describe(none).value(QStringLiteral("step")).toString(), QStringLiteral("select"));
                QCOMPARE(describe(none).value(QStringLiteral("access")).toString(), a);
            }
    }

    void access_that_is_in_force_needs_nobody() {
        for (const QString &a : {QStringLiteral("ok"), QStringLiteral("no_end"), QStringLiteral("none"), QStringLiteral("unknown")})
            for (const QString &role : kRoles)
                QCOMPARE(step(facts(role, QStringLiteral("open"), QStringLiteral("chosen"), {{QStringLiteral("access"), a}})), QStringLiteral("ready"));
    }

    void the_use_page_has_no_reserve_access() {
        const QJsonObject v = describe(facts(QStringLiteral("user"), QStringLiteral("open"), QStringLiteral("chosen"), {{QStringLiteral("access"), QStringLiteral("expired")}, {QStringLiteral("renewing"), true}}));
        QCOMPARE(v.value(QStringLiteral("step")).toString(), QStringLiteral("ready"));
        QCOMPARE(v.value(QStringLiteral("access")).toString(), QString());
    }

    // A renewal's answer stays on show after the state turns ok.
    void a_renewal_keeps_the_step_until_its_answer_is_dismissed() {
        QCOMPARE(step(facts(QStringLiteral("operator"), QStringLiteral("open"), QStringLiteral("chosen"), {{QStringLiteral("access"), QStringLiteral("ok")}, {QStringLiteral("renewing"), true}})), QStringLiteral("authorise"));
        // Not before the earlier steps.
        QCOMPARE(step(facts(QStringLiteral("operator"), QStringLiteral("locked"), QStringLiteral("chosen"), {{QStringLiteral("renewing"), true}})), QStringLiteral("unlock"));
    }

    // The quiet line says the reserve access on the operator's page, always; on another's only when it needs the person.
    void the_quiet_line_names_the_reserve_access_where_it_belongs() {
        const auto line = [](const QString &role, const QString &a) {
            return describe(facts(role, QStringLiteral("open"), QStringLiteral("chosen"), {{QStringLiteral("access"), a}})).value(QStringLiteral("access")).toString();
        };
        QCOMPARE(line(QStringLiteral("operator"), QStringLiteral("ok")), QStringLiteral("ok"));
        QCOMPARE(line(QStringLiteral("operator"), QStringLiteral("no_end")), QStringLiteral("no_end"));
        QCOMPARE(line(QStringLiteral("operator"), QStringLiteral("none")), QString());
        QCOMPARE(line(QStringLiteral("relayer"), QStringLiteral("ok")), QString());
        QCOMPARE(line(QStringLiteral("curator"), QStringLiteral("no_end")), QString());
        QCOMPARE(line(QStringLiteral("relayer"), QStringLiteral("soon")), QString());  // it is the step then, not the line
    }

    // A hot wallet is where the node signs without asking, and only there.
    void only_what_the_node_signs_on_its_own_is_a_hot_wallet() {
        const auto hot = [](const QString &role, const QJsonObject &more, const QString &choice = QStringLiteral("chosen")) {
            return describe(facts(role, QStringLiteral("open"), choice, more)).value(QStringLiteral("hot")).toBool();
        };
        // The relayer: while it pushes or answers on its own.
        QVERIFY(!hot(QStringLiteral("relayer"), {}));
        QVERIFY(hot(QStringLiteral("relayer"), {{QStringLiteral("autoRelay"), true}}));
        QVERIFY(hot(QStringLiteral("relayer"), {{QStringLiteral("autoDefend"), true}}));
        QVERIFY(!hot(QStringLiteral("relayer"), {{QStringLiteral("autoRelay"), true}}, QStringLiteral("none")));
        // The oracle: while the node keeps its prices fresh.
        QVERIFY(!hot(QStringLiteral("oracle"), {}));
        QVERIFY(hot(QStringLiteral("oracle"), {{QStringLiteral("oracleAuto"), true}}));
        QVERIFY(!hot(QStringLiteral("oracle"), {{QStringLiteral("autoRelay"), true}}));
        // The operator: while the node's access to the reserve is in force.
        for (const QString &a : {QStringLiteral("ok"), QStringLiteral("no_end"), QStringLiteral("soon"), QStringLiteral("urgent")})
            QVERIFY2(hot(QStringLiteral("operator"), {{QStringLiteral("access"), a}}), qPrintable(a));
        for (const QString &a : {QStringLiteral("expired"), QStringLiteral("none"), QStringLiteral("unknown")})
            QVERIFY2(!hot(QStringLiteral("operator"), {{QStringLiteral("access"), a}}), qPrintable(a));
        // The curator and the depositor sign on a click, whatever else is on.
        for (const QString &role : {QStringLiteral("curator"), QStringLiteral("user")})
            QVERIFY(!hot(role, {{QStringLiteral("autoRelay"), true}, {QStringLiteral("autoDefend"), true}, {QStringLiteral("oracleAuto"), true}, {QStringLiteral("access"), QStringLiteral("ok")}}));
    }

    // The facts hold no account and no text: one answer fits every account.
    void the_answer_depends_on_the_facts_alone() {
        const QJsonObject f = facts(QStringLiteral("relayer"), QStringLiteral("open"), QStringLiteral("chosen"));
        QJsonObject g = f;
        g.insert(QStringLiteral("account"), QStringLiteral("6060"));
        g.insert(QStringLiteral("name"), QStringLiteral("x"));
        QCOMPARE(describe(f), describe(g));
    }

    // What the QML tests read is what this says.
    void the_fixture_is_what_the_logic_says() {
        QFile file(QStringLiteral(SETUP_FIXTURE));
        QVERIFY2(file.open(QIODevice::ReadOnly), "tests/fixtures/setup_states.json");
        QJsonParseError err;
        const QJsonDocument doc = QJsonDocument::fromJson(file.readAll(), &err);
        QVERIFY2(err.error == QJsonParseError::NoError, qPrintable(err.errorString()));
        file.close();
        QJsonObject top = doc.object();
        const QJsonArray entries = top.value(QStringLiteral("states")).toArray();
        QVERIFY(!entries.isEmpty());
        const bool write = qEnvironmentVariableIsSet("ZXMR_SETUP_WRITE");
        QJsonArray out;
        for (const QJsonValue &e : entries) {
            const QJsonObject f = e.toObject().value(QStringLiteral("facts")).toObject();
            const QJsonObject want = describe(f);
            if (!write) QCOMPARE(e.toObject().value(QStringLiteral("view")).toObject(), want);
            out.append(QJsonObject{{QStringLiteral("facts"), f}, {QStringLiteral("view"), want}});
        }
        if (write) {
            top.insert(QStringLiteral("states"), out);
            QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
            // One state a line, sorted keys: a diff shows what changed.
            QByteArray text = "{\n \"_comment\": " + QJsonDocument(QJsonArray{top.value(QStringLiteral("_comment"))}).toJson(QJsonDocument::Compact).mid(1);
            text.chop(1);
            text += ",\n \"states\": [\n";
            for (int i = 0; i < out.size(); ++i)
                text += "  " + QJsonDocument(out[i].toObject()).toJson(QJsonDocument::Compact) + (i + 1 < out.size() ? ",\n" : "\n");
            text += " ]\n}\n";
            file.write(text);
        }
    }
};

QTEST_GUILESS_MAIN(SetupLogicTest)
#include "setup_logic_test.moc"
