// What the app says while it reads (src/read_logic.h), with the clock in the test's hand.
#include <QJsonDocument>
#include <QtTest>

#include "read_logic.h"

using namespace zxmrread;

namespace {

const QString ok = QStringLiteral(R"({"ok":true,"result":{}})");
QString failure(const QString &error) { return QStringLiteral(R"({"ok":false,"error":"%1"})").arg(error); }
QString text(const Tracker &t, qint64 now) { return t.status(now).value(QStringLiteral("text")).toString(); }
QString state(const Tracker &t, qint64 now) { return t.status(now).value(QStringLiteral("state")).toString(); }

}  // namespace

class ReadLogicTest : public QObject {
    Q_OBJECT
private slots:
    void nothing_is_said_while_nothing_is_read() {
        Tracker t;
        QCOMPARE(state(t, 0), QStringLiteral("idle"));
        QCOMPARE(text(t, 0), QString());
        QVERIFY(!t.reading());
    }

    void a_read_is_named_with_where_it_reads() {
        Tracker t;
        t.begin(QStringLiteral("c1"), QStringLiteral("zxmr_module"), QStringLiteral("state"), 0);
        QCOMPARE(state(t, 10), QStringLiteral("reading"));
        QCOMPARE(text(t, 10), QStringLiteral("Reading the bridge program on LEZ…"));
        t.finish(QStringLiteral("c1"), ok, 20);
        QVERIFY(!t.reading());
        QCOMPARE(state(t, 30), QStringLiteral("idle"));
    }

    void each_kind_of_read_has_its_words() {
        const struct { const char *module, *method, *words; } rows[] = {
            {"lez_core", "get_balance", "Reading your account…"},
            {"lez_core", "list_accounts", "Reading the wallet's accounts…"},
            {"zxmr_module", "oracle_status", "Reading the price feeds on LEZ…"},
            {"monero_attestation_module", "attestation", "Reading the attestation program on LEZ…"},
            {"monero_node_module", "get_info", "Reading your Monero node…"},
        };
        for (const auto &r : rows) {
            Tracker t;
            t.begin(QStringLiteral("c"), QString::fromLatin1(r.module), QString::fromLatin1(r.method), 0);
            QCOMPARE(text(t, 1), QString::fromUtf8(r.words));
        }
    }

    void a_write_is_not_a_read() {
        Tracker t;
        for (const char *m : {"submit", "deploy", "prove_deposit", "configure", "stake"}) {
            t.begin(QStringLiteral("c"), QStringLiteral("zxmr_module"), QString::fromLatin1(m), 0);
            QVERIFY2(!t.reading(), m);
        }
        QVERIFY(describe(QStringLiteral("lez_core"), QStringLiteral("transfer_public")).group.isEmpty());
    }

    void reads_of_one_kind_are_counted_together() {
        Tracker t;
        for (int i = 1; i <= 7; ++i)
            t.begin(QStringLiteral("t%1").arg(i), QStringLiteral("zxmr_module"), QStringLiteral("token"), 0);
        QCOMPARE(text(t, 5), QStringLiteral("Reading markets (0 of 7)…"));
        for (int i = 1; i <= 3; ++i) t.finish(QStringLiteral("t%1").arg(i), ok, 100);
        QCOMPARE(text(t, 200), QStringLiteral("Reading markets (3 of 7)…"));
        const QJsonObject s = t.status(200);
        QCOMPARE(s.value(QStringLiteral("done")).toInt(), 3);
        QCOMPARE(s.value(QStringLiteral("total")).toInt(), 7);
        for (int i = 4; i <= 7; ++i) t.finish(QStringLiteral("t%1").arg(i), ok, 300);
        QVERIFY(!t.reading());
    }

    void a_single_read_has_no_count() {
        Tracker t;
        t.begin(QStringLiteral("t"), QStringLiteral("zxmr_module"), QStringLiteral("token"), 0);
        QCOMPARE(text(t, 5), QStringLiteral("Reading markets…"));
    }

    void the_next_kind_starts_its_own_count() {
        Tracker t;
        t.begin(QStringLiteral("a"), QStringLiteral("zxmr_module"), QStringLiteral("token"), 0);
        t.begin(QStringLiteral("b"), QStringLiteral("zxmr_module"), QStringLiteral("token"), 0);
        t.finish(QStringLiteral("a"), ok, 10);
        t.finish(QStringLiteral("b"), ok, 10);
        t.begin(QStringLiteral("c"), QStringLiteral("zxmr_module"), QStringLiteral("collateral"), 20);
        QCOMPARE(text(t, 30), QStringLiteral("Reading collateral balances…"));
    }

    void a_slow_read_says_who_it_waits_for_and_how_long() {
        Tracker t;
        t.begin(QStringLiteral("c"), QStringLiteral("zxmr_module"), QStringLiteral("state"), 1000);
        QCOMPARE(text(t, 1000 + kSlowMs - 1), QStringLiteral("Reading the bridge program on LEZ…"));
        QCOMPARE(text(t, 1000 + 12000), QStringLiteral("Waiting for LEZ to answer (12 s)"));
        QCOMPARE(t.status(13000).value(QStringLiteral("waitedSec")).toInt(), 12);
        QCOMPARE(t.oldestMs(13000), 12000);
        Tracker n;
        n.begin(QStringLiteral("c"), QStringLiteral("monero_node_module"), QStringLiteral("get_info"), 0);
        QCOMPARE(text(n, 9000), QStringLiteral("Waiting for your Monero node to answer (9 s)"));
    }

    void the_wallets_sync_is_said_while_it_is_behind() {
        Tracker t;
        t.begin(QStringLiteral("c"), QStringLiteral("zxmr_module"), QStringLiteral("state"), 0);
        t.setSync(19820, 19827);
        QCOMPARE(text(t, 3000), QStringLiteral("LEZ wallet syncing: block 19820 of 19827"));
        QVERIFY(t.status(3000).value(QStringLiteral("syncing")).toBool());
        // Even past the point a read counts as slow: the sync is why.
        QCOMPARE(text(t, 20000), QStringLiteral("LEZ wallet syncing: block 19820 of 19827"));
        // Caught up, or no wallet open (0 of 0): the plain words.
        t.setSync(19827, 19827);
        QCOMPARE(text(t, 3000), QStringLiteral("Reading the bridge program on LEZ…"));
        t.setSync(0, 0);
        QCOMPARE(text(t, 3000), QStringLiteral("Reading the bridge program on LEZ…"));
    }

    void an_old_sync_does_not_carry_into_the_next_burst() {
        Tracker t;
        t.begin(QStringLiteral("a"), QStringLiteral("zxmr_module"), QStringLiteral("state"), 0);
        t.setSync(1, 9);
        t.finish(QStringLiteral("a"), ok, 100);
        t.begin(QStringLiteral("b"), QStringLiteral("zxmr_module"), QStringLiteral("state"), 100 + kBurstGapMs + 1);
        QCOMPARE(text(t, 100 + kBurstGapMs + 2), QStringLiteral("Reading the bridge program on LEZ…"));
    }

    void a_timeout_says_what_was_not_read() {
        Tracker t;
        t.begin(QStringLiteral("c"), QStringLiteral("zxmr_module"), QStringLiteral("state"), 0);
        t.finish(QStringLiteral("c"), failure(noAnswer(QStringLiteral("zxmr_module.state"), QStringLiteral("timeout"), QString())), 60000);
        QCOMPARE(state(t, 60001), QStringLiteral("failed"));
        QCOMPARE(text(t, 60001), QStringLiteral("LEZ did not answer: the bridge program on LEZ was not read (waited 60 s)"));
    }

    void an_error_says_what_failed_and_why() {
        Tracker t;
        t.begin(QStringLiteral("c"), QStringLiteral("lez_core"), QStringLiteral("get_balance"), 0);
        t.finish(QStringLiteral("c"), failure(QStringLiteral("lez_core.get_balance gave no balance")), 50);
        QCOMPARE(text(t, 60), QStringLiteral("Could not read your account: lez_core.get_balance gave no balance"));
    }

    void a_state_to_set_up_is_not_a_failure() {
        for (const char *e : {"wallet_closed: LEZ gave no account", "not_deployed: x", "attestation_not_initialized: y",
                              "the program is not initialized", "lez_core: Null wallet handle"}) {
            Tracker t;
            t.begin(QStringLiteral("c"), QStringLiteral("zxmr_module"), QStringLiteral("state"), 0);
            t.finish(QStringLiteral("c"), failure(QString::fromLatin1(e)), 5);
            QCOMPARE(state(t, 6), QStringLiteral("idle"));
            QVERIFY2(isSetupState(QString::fromLatin1(e)), e);
        }
        QVERIFY(!isSetupState(QStringLiteral("lez_core: connection refused")));
    }

    void the_first_failure_of_a_burst_stays_until_a_new_burst() {
        Tracker t;
        t.begin(QStringLiteral("a"), QStringLiteral("zxmr_module"), QStringLiteral("records"), 0);
        t.finish(QStringLiteral("a"), failure(QStringLiteral("boom")), 10);
        // The refresh goes on with its next read, a moment later: the failure is still its.
        t.begin(QStringLiteral("b"), QStringLiteral("zxmr_module"), QStringLiteral("oracle_status"), 200);
        QCOMPARE(state(t, 210), QStringLiteral("reading"));
        t.finish(QStringLiteral("b"), failure(QStringLiteral("second")), 220);
        QCOMPARE(text(t, 230), QStringLiteral("Could not read the bridge's records on LEZ: boom"));
        // A refresh later is a new burst.
        t.begin(QStringLiteral("c"), QStringLiteral("zxmr_module"), QStringLiteral("records"), 5000);
        t.finish(QStringLiteral("c"), ok, 5010);
        QCOMPARE(state(t, 5020), QStringLiteral("idle"));
    }

    void the_backends_no_answer_text_is_known_again() {
        const QString e = noAnswer(QStringLiteral("lez_core.list_accounts"), QStringLiteral("timeout"), QStringLiteral("slow"));
        QCOMPARE(e, QStringLiteral("lez_core.list_accounts did not answer (timeout: slow)"));
        QVERIFY(isNoAnswer(e));
        QVERIFY(!isNoAnswer(QStringLiteral("boom")));
    }

    void an_answer_for_a_call_not_tracked_is_ignored() {
        Tracker t;
        t.finish(QStringLiteral("nope"), failure(QStringLiteral("x")), 0);
        QCOMPARE(state(t, 1), QStringLiteral("idle"));
    }
};

QTEST_GUILESS_MAIN(ReadLogicTest)
#include "read_logic_test.moc"
