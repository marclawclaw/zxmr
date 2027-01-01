#pragma once

#include <QHash>
#include <QJsonObject>
#include <QList>
#include <QString>
#include <QStringList>

#include <optional>

// What the app says while it reads LEZ (and its other nodes): which read is going, how far along
// it is, what it waits for, and what failed. The backend sees every call the view relays
// (ZxmrUi.callModule), so it keeps the account here and publishes it as `readingJson`; the view
// only shows `text`. Qt Core alone: tests/backend/read_logic_test.cpp.
//
//   { state: "idle" | "reading" | "failed", text, unanswered, done, total, waitedSec, syncing }
//
// `text` is a whole sentence: "Reading the bridge program on LEZ…", "Reading markets (3 of 7)…",
// "LEZ wallet syncing: block 19820 of 19827", "Waiting for the attestation module to answer
// (12 s)", or, after a failure, what was not read and why.
//
// A read that got no answer is asked again until it is answered: the backend says when (Tracker::settled)
// and the view reads again. `unanswered` is its sentence, whatever else is read meanwhile; "" when there is none.
namespace zxmrread {

// A call that is a read worth saying, or nothing (`group` empty: a write, which has its own
// progress in the view).
struct Step {
    QString group;    // reads of one group are counted together: the markets' tokens, say
    QString what;     // "the bridge program on LEZ"; the sentence is "Reading <what>…"
    QString answerer; // the module asked: "the attestation module"
    QString waitsOn;  // what may hold that module up: "it may be waiting on LEZ"
};
Step describe(const QString &module, const QString &method);

// A call that got no answer from its module ("<module.method> did not answer (<code>: <why>)"):
// the backend makes this text.
QString noAnswer(const QString &name, const QString &code, const QString &why);
// Whether `error` says that a module did not answer: the one asked (noAnswer), or one it asked in turn
// ("lez_core: call timed out after 30000ms"). The words are the SDK's, as zxmr_module's headers.rs knows them.
bool isNoAnswer(const QString &error);

// An answer that is a state to set up, not a failure (wallet_closed, not_deployed, not_initialized).
bool isSetupState(const QString &error);

// Seconds a read may take before the line says it is waiting.
constexpr qint64 kSlowMs = 8000;
// And before the wallet's sync is asked: a read that takes longer may be waiting on it.
constexpr qint64 kSyncAfterMs = 2000;

// Reads this close together are one burst: the failure of one is kept until the next burst.
constexpr qint64 kBurstGapMs = 1500;

// Before the view reads again what got no answer: this long, doubled each time something still gets none, up to the most.
constexpr int kRetryFirstMs = 5000;
constexpr int kRetryMostMs = 60000;

// A read as the view asked it.
struct Read {
    QString module, method, argsJson;
};

class Tracker {
public:
    // A described call goes out / its answer (the module's JSON `{ ok, result | error }`) came.
    // Calls that are not reads are ignored by both.
    void begin(const QString &callId, const Read &read, qint64 nowMs);
    void finish(const QString &callId, const QString &payload, qint64 nowMs);

    // No read has been out for a moment. In how long the view has to read again, for what got no answer;
    // nothing when everything was answered.
    std::optional<int> settled();
    // The view is told to read again: these ("<module>.<method>", each once). What got no answer before and is not among what it asks now, or is
    // answered now, is dropped once that has settled: nobody needs it any more.
    QStringList readingAgain();

    // The LEZ wallet's sync, as lez_core says it (0, 0: no wallet open or not known).
    void setSync(qint64 lastSynced, qint64 currentHeight);

    bool reading() const { return !m_flight.isEmpty(); }
    // How long the oldest read has been out: whether the sync is worth asking.
    qint64 oldestMs(qint64 nowMs) const;

    QJsonObject status(qint64 nowMs) const;

private:
    struct Flight { Step step; Read read; qint64 since = 0; };
    struct Group { int issued = 0; int completed = 0; int inFlight = 0; };
    QHash<QString, Flight> m_flight;
    QList<QString> m_order;  // call ids, oldest first
    QHash<QString, Group> m_groups;
    // The failure of this burst of reads (cleared when a new one begins after all had settled).
    QString m_failed;
    // The reads that got no answer, oldest first. `old`: from before the view was told to read again.
    struct Unanswered { Read read; QString text; bool old = false; };
    QList<Unanswered> m_unanswered;
    bool m_again = false;
    int m_retryMs = kRetryFirstMs;
    qint64 m_last = 0, m_current = 0;
    qint64 m_settledAt = -1000000;
};

}  // namespace zxmrread
