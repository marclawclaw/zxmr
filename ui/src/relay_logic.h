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
// of the core modules: the reads it shows, its two configs, a submission, a proof, a challenge, the Monero node of a
// network and its last blocks' headers.
namespace zxmrrelay {

// A LIDL `uint` (qulonglong in the typed client), `tstr` (QString) or `bool`.
enum class Arg { Count, Text, Flag };

struct Method {
    QString module;
    QString method;
    QList<Arg> args;
};

// The allow-list, in the order the view uses it. The curator's logic (curate_*, reads that build and check, send nothing) and the testnet price feeds' calls (oracle_*, feed_*, token_info) come
// last, as a group of their own (relay_logic.cpp, oracleCalls; the Deploy page's, deployCalls): its feed, token and price arguments are checked
// too: a feed is 64 hex digits, a token is `native` or 64 hex digits, a price a decimal number more than zero.
const QList<Method> &allowed();

// A call, read: its pair from the allow-list and its arguments, or why it is refused.
struct Call {
    const Method *method = nullptr;
    QVariantList args;  // qulonglong for a Count, QString for a Text, bool for a Flag
    QString error;      // non-empty: refused, nothing goes out
};

// `argsJson` is a JSON array. A pair not on the list is refused, and so are a wrong number of
// arguments, a Count that is not a whole number (a JSON number, or a decimal string for one past
// 2^53), a Text that is not a string and a Flag that is not a boolean. raw_json_rpc reads the last headers only
// (readHeaderRange). prove_deposit's wallet password must be empty: no wallet
// password crosses zXMR's view.
Call read(const QString &module, const QString &method, const QString &argsJson);

// monero_node_module's raw_json_rpc goes out for one read only: `get_block_headers_range` with
// `{ "start_height", "end_height" }`, whole numbers, at most kMaxHeaderRange headers. Empty if
// so, else why not.
constexpr qulonglong kMaxHeaderRange = 20;
QString readHeaderRange(const QString &rpcMethod, const QString &paramsJson);

// `{ "ok": false, "error": error }`, as the view unwraps it.
QString refusal(const QString &error);

}  // namespace zxmrrelay
