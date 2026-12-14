#pragma once

#include <QHash>
#include <QJsonObject>
#include <QList>
#include <QString>

// What the app says while it reads LEZ (and its other nodes): which read is going, how far along
// it is, what it waits for, and what failed. The backend sees every call the view relays
// (ZxmrUi.callModule), so it keeps the account here and publishes it as `readingJson`; the view
// only shows `text`. Qt Core alone: tests/backend/read_logic_test.cpp.
//
//   { state: "idle" | "reading" | "failed", text, done, total, waitedSec, syncing }
//
// `text` is a whole sentence: "Reading the bridge program on LEZ…", "Reading markets (3 of 7)…",
// "LEZ wallet syncing: block 19820 of 19827", "Waiting for LEZ to answer (12 s)", or, after a
// failure, what was not read and why.
namespace zxmrread {

// A call that is a read worth saying, or nothing (`group` empty: a write, which has its own
// progress in the view).
struct Step {
    QString group;    // reads of one group are counted together: the markets' tokens, say
    QString what;     // "the bridge program on LEZ"; the sentence is "Reading <what>…"
    QString waitsFor; // who answers: "LEZ", "your Monero node"
};
Step describe(const QString &module, const QString &method);

// A call that got no answer from its module ("<module.method> did not answer (<code>: <why>)"):
// the backend makes this text, and finish() knows it by the same function.
QString noAnswer(const QString &name, const QString &code, const QString &why);
bool isNoAnswer(const QString &error);

// An answer that is a state to set up, not a failure (wallet_closed, not_deployed, not_initialized).
bool isSetupState(const QString &error);

// Seconds a read may take before the line says it is waiting.
constexpr qint64 kSlowMs = 8000;
// And before the wallet's sync is asked: a read that takes longer may be waiting on it.
constexpr qint64 kSyncAfterMs = 2000;

// Reads this close together are one burst: the failure of one is kept until the next burst.
constexpr qint64 kBurstGapMs = 1500;

class Tracker {
public:
    // A described call goes out / its answer (the module's JSON `{ ok, result | error }`) came.
    // Calls that are not reads are ignored by both.
    void begin(const QString &callId, const QString &module, const QString &method, qint64 nowMs);
    void finish(const QString &callId, const QString &payload, qint64 nowMs);

    // The LEZ wallet's sync, as lez_core says it (0, 0: no wallet open or not known).
    void setSync(qint64 lastSynced, qint64 currentHeight);

    bool reading() const { return !m_flight.isEmpty(); }
    // How long the oldest read has been out: whether the sync is worth asking.
    qint64 oldestMs(qint64 nowMs) const;

    QJsonObject status(qint64 nowMs) const;

private:
    struct Flight { Step step; qint64 since = 0; };
    struct Group { int issued = 0; int completed = 0; int inFlight = 0; };
    QHash<QString, Flight> m_flight;
    QList<QString> m_order;  // call ids, oldest first
    QHash<QString, Group> m_groups;
    // The failure of this burst of reads (cleared when a new one begins after all had settled).
    QString m_failed;
    qint64 m_last = 0, m_current = 0;
    qint64 m_settledAt = -1000000;
};

}  // namespace zxmrread
