#pragma once

#include <QJsonObject>
#include <QString>

// Following a zxmr_module background job, with Qt Core alone (tests/backend/job_logic_test.cpp).
//
// zxmr_module's calls that send to LEZ or build a proof (submit, register_vault, prove_deposit, ...)
// answer at once with a job, { ok: true, result: { job, kind, label, state, text, ... } }, and
// `job_status(job)` reads it: state "queued" or "running" with `text` (a sentence for the person),
// then "done" with `result` (what the call returned once) or "failed" with `error`. The backend
// starts the call, reads that reply here, polls job_status once a second, reads each reply here,
// and when the job ends hands its own code the { ok, result | error } object the blocking call used
// to return. ZxmrUiBackend makes the calls and the timers; these are the decisions.
namespace zxmrjob {

// The start call has its short deadline: it answers at once, so a long wait means the module is stuck.
constexpr int kStartMs = 30000;
// One poll of job_status, and how often to ask.
constexpr int kPollTimeoutMs = 20000;
constexpr int kPollEveryMs = 1000;
// Polls that may fail one after another before the follower gives up (the next one does).
constexpr int kFailedPollsTolerated = 5;

// What the start call's reply means.
struct Start {
    enum Kind {
        Following,  // a job was queued: poll `job`
        Ended       // nothing to follow: `answered` and `reply` are what the blocking call would have given
    };
    Kind kind = Ended;
    qulonglong job = 0;
    QString text;  // Following: the sentence to show
    bool answered = true;
    QJsonObject reply;
};

// `answered` is whether the call got a reply at all, `reply` the module's { ok, result | error }.
// A refusal ({ ok: false }) and a reply that is no job (an older module that blocked) end the flow
// with the reply as it came; a job that is already over ends it with its outcome.
Start afterStart(bool answered, const QJsonObject &reply);

// What one job_status reply means.
struct Poll {
    enum Kind {
        Continue,    // queued or running: show `text`, ask again in kPollEveryMs
        DoneOk,      // it ended well: `reply` is { ok: true, result }
        DoneFailed,  // it ended in failure: `reply` is { ok: false, error, refusal, sending, unsure }, as job_status has them
        GiveUp       // the module stopped answering: `reply` is { ok: false, error, unsure: true } (say so, and check before trying again)
    };
    Kind kind = Continue;
    QString text;
    bool sending = false;  // Continue: what the job needed first is done, and it is on its LEZ transaction
    QJsonObject reply;
    int failedPolls = 0;  // consecutive failed polls so far, to pass to the next afterPoll
};

// `answered`/`reply` are job_status's; `failedBefore` the failed polls in a row until now (0 at the
// first). A poll that got no answer, or an { ok: false } one (an unknown job, say), counts as failed
// and the job goes on; the kFailedPollsTolerated + 1st in a row gives up.
Poll afterPoll(bool answered, const QJsonObject &reply, int failedBefore);

// The words when the module stopped answering while the job may still have run.
QString gaveUpText(const QString &lastError);

}  // namespace zxmrjob
