// Following a zxmr_module background job (src/job_logic.h): what the start call's reply and each
// job_status reply mean for the backend's prove and open-vault flows.
#include <QJsonDocument>
#include <QJsonObject>
#include <QtTest>

#include "job_logic.h"

using namespace zxmrjob;

namespace {

QJsonObject obj(const char *json) { return QJsonDocument::fromJson(QByteArray(json)).object(); }

// A reply of zxmr_module's { ok: true, result: <job> }.
QJsonObject jobReply(const QString &state, const QString &text = QString(), const QJsonValue &result = QJsonValue::Null,
                     const QString &error = QString())
{
    QJsonObject job{{QStringLiteral("job"), 7}, {QStringLiteral("kind"), QStringLiteral("prove_deposit")},
                    {QStringLiteral("state"), state}, {QStringLiteral("text"), text}};
    job.insert(QStringLiteral("result"), result);
    job.insert(QStringLiteral("error"), error.isEmpty() ? QJsonValue::Null : QJsonValue(error));
    return QJsonObject{{QStringLiteral("ok"), true}, {QStringLiteral("result"), job}};
}

}  // namespace

class JobLogicTest : public QObject {
    Q_OBJECT
private slots:
    // -- the start call ------------------------------------------------------

    void a_queued_job_is_followed_with_its_sentence() {
        const Start s = afterStart(true, jobReply(QStringLiteral("queued"), QStringLiteral("Proving the deposit: waiting for 1 other job")));
        QCOMPARE(s.kind, Start::Following);
        QCOMPARE(s.job, 7ULL);
        QCOMPARE(s.text, QStringLiteral("Proving the deposit: waiting for 1 other job"));
    }

    void a_job_with_no_sentence_still_says_something() {
        const Start s = afterStart(true, jobReply(QStringLiteral("running")));
        QCOMPARE(s.kind, Start::Following);
        QVERIFY(!s.text.isEmpty());
    }

    void a_refused_start_ends_with_the_refusal_as_it_came() {
        const QJsonObject refusal = obj("{\"ok\":false,\"error\":\"collateral index out of range\"}");
        const Start s = afterStart(true, refusal);
        QCOMPARE(s.kind, Start::Ended);
        QVERIFY(s.answered);
        QCOMPARE(s.reply, refusal);
    }

    void a_start_with_no_answer_ends_unanswered() {
        const Start s = afterStart(false, QJsonObject());
        QCOMPARE(s.kind, Start::Ended);
        QVERIFY(!s.answered);
    }

    void a_reply_that_is_no_job_ends_with_that_reply() {
        // A module that still blocked would answer with the result itself.
        const QJsonObject old = obj("{\"ok\":true,\"result\":{\"txid\":\"ab\"}}");
        const Start s = afterStart(true, old);
        QCOMPARE(s.kind, Start::Ended);
        QCOMPARE(s.reply, old);
    }

    void a_job_already_over_at_the_start_ends_with_its_outcome() {
        const Start done = afterStart(true, jobReply(QStringLiteral("done"), QString(), obj("{\"tx\":\"x\"}")));
        QCOMPARE(done.kind, Start::Ended);
        QCOMPARE(done.reply, obj("{\"ok\":true,\"result\":{\"tx\":\"x\"}}"));
        const Start failed = afterStart(true, jobReply(QStringLiteral("failed"), QString(), QJsonValue::Null, QStringLiteral("no luck")));
        QCOMPARE(failed.kind, Start::Ended);
        QCOMPARE(failed.reply, obj("{\"ok\":false,\"error\":\"no luck\"}"));
    }

    // -- job_status ----------------------------------------------------------

    void a_running_job_goes_on_with_its_sentence() {
        const Poll p = afterPoll(true, jobReply(QStringLiteral("running"), QStringLiteral("Sending to LEZ (12 s)")), 0);
        QCOMPARE(p.kind, Poll::Continue);
        QCOMPARE(p.text, QStringLiteral("Sending to LEZ (12 s)"));
        QCOMPARE(p.failedPolls, 0);
    }

    void a_done_job_gives_the_result_the_blocking_call_gave() {
        const Poll p = afterPoll(true, jobReply(QStringLiteral("done"), QStringLiteral("x"), obj("{\"txid\":\"ab\"}")), 0);
        QCOMPARE(p.kind, Poll::DoneOk);
        QCOMPARE(p.reply, obj("{\"ok\":true,\"result\":{\"txid\":\"ab\"}}"));
    }

    void a_done_job_that_was_included_in_a_block_says_so() {
        QJsonObject reply = jobReply(QStringLiteral("done"), QStringLiteral("x"), obj("{\"txid\":\"ab\"}"));
        QJsonObject job = reply.value(QStringLiteral("result")).toObject();
        job.insert(QStringLiteral("sent"), QStringLiteral("Included in LEZ block 1234"));
        reply.insert(QStringLiteral("result"), job);
        const Poll p = afterPoll(true, reply, 0);
        QCOMPARE(p.kind, Poll::DoneOk);
        QCOMPARE(p.reply, obj("{\"ok\":true,\"result\":{\"txid\":\"ab\"},\"sent\":\"Included in LEZ block 1234\"}"));
    }

    void a_failed_job_gives_its_error() {
        const Poll p = afterPoll(true, jobReply(QStringLiteral("failed"), QString(), QJsonValue::Null,
                                                QStringLiteral("the transaction is not in the block")), 2);
        QCOMPARE(p.kind, Poll::DoneFailed);
        QCOMPARE(p.reply, obj("{\"ok\":false,\"error\":\"the transaction is not in the block\"}"));
    }

    void a_failed_job_with_no_error_still_fails_in_words() {
        const Poll p = afterPoll(true, jobReply(QStringLiteral("failed")), 0);
        QCOMPARE(p.kind, Poll::DoneFailed);
        QVERIFY(!p.reply.value(QStringLiteral("error")).toString().isEmpty());
        QVERIFY(!p.reply.value(QStringLiteral("ok")).toBool());
    }

    void failed_polls_are_counted_and_the_job_goes_on() {
        // The text is empty: the caller keeps the last sentence it showed.
        Poll p = afterPoll(false, QJsonObject(), 0);
        QCOMPARE(p.kind, Poll::Continue);
        QCOMPARE(p.failedPolls, 1);
        QVERIFY(p.text.isEmpty());
        p = afterPoll(true, obj("{\"ok\":false,\"error\":\"no job 7: gone\"}"), p.failedPolls);
        QCOMPARE(p.kind, Poll::Continue);
        QCOMPARE(p.failedPolls, 2);
    }

    void five_failed_polls_in_a_row_are_borne_and_the_sixth_gives_up() {
        int failed = 0;
        for (int i = 1; i <= kFailedPollsTolerated; ++i) {
            const Poll p = afterPoll(false, QJsonObject(), failed);
            QVERIFY2(p.kind == Poll::Continue, qPrintable(QStringLiteral("poll %1").arg(i)));
            failed = p.failedPolls;
        }
        QCOMPARE(failed, 5);
        const Poll last = afterPoll(true, obj("{\"ok\":false,\"error\":\"timed out\"}"), failed);
        QCOMPARE(last.kind, Poll::GiveUp);
        QVERIFY(!last.reply.value(QStringLiteral("ok")).toBool());
        const QString why = last.reply.value(QStringLiteral("error")).toString();
        QVERIFY2(why.contains(QStringLiteral("stopped answering")), qPrintable(why));
        QVERIFY2(why.contains(QStringLiteral("check")), qPrintable(why));
        QVERIFY2(why.contains(QStringLiteral("timed out")), qPrintable(why));
    }

    void a_good_poll_starts_the_count_again() {
        // Five failures, then an answer: the job goes on, and the caller passes 0 next.
        const Poll good = afterPoll(true, jobReply(QStringLiteral("running"), QStringLiteral("still going")), 5);
        QCOMPARE(good.kind, Poll::Continue);
        QCOMPARE(good.failedPolls, 0);
        // And a job that ended is reported as ended, however many polls failed before.
        QCOMPARE(afterPoll(true, jobReply(QStringLiteral("done"), QString(), QJsonValue(1)), 5).kind, Poll::DoneOk);
    }

    void a_reply_that_is_no_job_status_counts_as_a_failed_poll() {
        const Poll p = afterPoll(true, obj("{\"ok\":true,\"result\":{\"hello\":1}}"), 0);
        QCOMPARE(p.kind, Poll::Continue);
        QCOMPARE(p.failedPolls, 1);
    }
};

QTEST_GUILESS_MAIN(JobLogicTest)
#include "job_logic_test.moc"
