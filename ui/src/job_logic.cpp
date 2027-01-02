#include "job_logic.h"

namespace zxmrjob {

namespace {

const QString kOk = QStringLiteral("ok");
const QString kResult = QStringLiteral("result");
const QString kError = QStringLiteral("error");
const QString kUnsure = QStringLiteral("unsure");
const QString kState = QStringLiteral("state");

bool isJob(const QJsonValue &v)
{
    if (!v.isObject()) return false;
    const QJsonObject o = v.toObject();
    return o.value(QStringLiteral("job")).isDouble() && o.value(kState).isString();
}

QString sentence(const QJsonObject &job)
{
    const QString t = job.value(QStringLiteral("text")).toString();
    return t.isEmpty() ? QStringLiteral("Waiting for zxmr_module") : t;
}

QJsonObject failure(const QString &error) { return QJsonObject{{kOk, false}, {kError, error}}; }

}  // namespace

Start afterStart(bool answered, const QJsonObject &reply)
{
    Start s;
    if (!answered || !reply.value(kOk).toBool() || !isJob(reply.value(kResult))) {
        s.kind = Start::Ended;
        s.answered = answered;
        s.reply = reply;
        return s;
    }
    const QJsonObject job = reply.value(kResult).toObject();
    const QString state = job.value(kState).toString();
    if (state == QStringLiteral("done") || state == QStringLiteral("failed")) {
        const Poll p = afterPoll(true, reply, 0);
        s.kind = Start::Ended;
        s.reply = p.reply;
        return s;
    }
    s.kind = Start::Following;
    s.job = static_cast<qulonglong>(job.value(QStringLiteral("job")).toDouble());
    s.text = sentence(job);
    return s;
}

Poll afterPoll(bool answered, const QJsonObject &reply, int failedBefore)
{
    Poll p;
    const QJsonValue jobValue = reply.value(kResult);
    if (answered && reply.value(kOk).toBool() && isJob(jobValue)) {
        const QJsonObject job = jobValue.toObject();
        const QString state = job.value(kState).toString();
        if (state == QStringLiteral("done")) {
            p.kind = Poll::DoneOk;
            p.reply = QJsonObject{{kOk, true}, {kResult, job.value(kResult)}};
            // The LEZ transaction's state, when it sent one: "Included in LEZ block 1234".
            const QString sent = job.value(QStringLiteral("sent")).toString();
            if (!sent.isEmpty()) p.reply.insert(QStringLiteral("sent"), sent);
        } else if (state == QStringLiteral("failed")) {
            const QString e = job.value(kError).toString();
            p.kind = Poll::DoneFailed;
            p.reply = failure(e.isEmpty() ? QStringLiteral("it failed") : e);
            for (const QString &key : {QStringLiteral("refusal"), QStringLiteral("sending"), kUnsure})
                if (job.contains(key)) p.reply.insert(key, job.value(key));
        } else {
            p.kind = Poll::Continue;
            p.text = sentence(job);
            p.sending = job.value(QStringLiteral("sending")).toBool();
        }
        return p;
    }
    // No answer, a refusal, or a reply that is no job: the job may be going on all the same.
    p.failedPolls = failedBefore + 1;
    QString why = answered ? reply.value(kError).toString() : QString();
    if (answered && why.isEmpty()) why = QStringLiteral("its answer is not a job's status");
    if (p.failedPolls > kFailedPollsTolerated) {
        p.kind = Poll::GiveUp;
        p.reply = failure(gaveUpText(why));
        p.reply.insert(kUnsure, true);
    } else {
        p.kind = Poll::Continue;  // text stays what it was: the caller keeps its last
    }
    return p;
}

QString gaveUpText(const QString &lastError)
{
    QString s = QStringLiteral("zxmr_module stopped answering while this ran. It may still have gone through: "
                               "check its result before trying again");
    if (!lastError.isEmpty()) s += QStringLiteral(" (last answer: %1)").arg(lastError);
    return s + QLatin1Char('.');
}

}  // namespace zxmrjob
