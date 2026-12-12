#pragma once

#include <QList>
#include <QString>
#include <QVariantList>

// What the view may call through the backend (ZxmrUi.callModule), without the calls: the
// allow-list of (module, method) pairs, each with its arguments' types, and the arguments read
// from the view's JSON. ZxmrUiBackend makes the calls with the typed clients; tests/backend checks
// these with Qt Core alone.
//
// In Basecamp's sandbox the view reaches its backend only, so this is the whole of what it can ask
// of the core modules: the reads it shows, its two configs, a submission, a proof, a challenge and
// the Monero node of a network.
namespace zxmrrelay {

// A LIDL `uint` (qulonglong in the typed client) or `tstr` (QString).
enum class Arg { Count, Text };

struct Method {
    QString module;
    QString method;
    QList<Arg> args;
};

// The allow-list, in the order the view uses it.
const QList<Method> &allowed();

// A call, read: its pair from the allow-list and its arguments, or why it is refused.
struct Call {
    const Method *method = nullptr;
    QVariantList args;  // qulonglong for a Count, QString for a Text
    QString error;      // non-empty: refused, nothing goes out
};

// `argsJson` is a JSON array. A pair not on the list is refused, and so are a wrong number of
// arguments, a Count that is not a whole number (a JSON number, or a decimal string for one past
// 2^53) and a Text that is not a string. prove_deposit's wallet password must be empty: no wallet
// password crosses zXMR's view.
Call read(const QString &module, const QString &method, const QString &argsJson);

// `{ "ok": false, "error": error }`, as the view unwraps it.
QString refusal(const QString &error);

}  // namespace zxmrrelay
