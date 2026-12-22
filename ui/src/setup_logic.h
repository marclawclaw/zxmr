#pragma once

#include <QJsonObject>
#include <QString>

// What the top of a role's page asks of the person next, with Qt Core alone:
// tests/backend/setup_logic_test.cpp. The LEZ wallet and the role's account are one domain, read in
// one order: the wallet is unlocked first (nothing can be listed or signed from a locked one), then
// the role's account is chosen, then what the node is allowed to do on its own is in force. The view
// shows ONE block with the first step that is not done, and the rest as one quiet line; it draws
// what this says and words it.
//
// `facts` (what the view read; no text, no account, so that one answer fits every account):
//   role      "curator" | "operator" | "oracle" | "user" | "relayer"
//   wallet    "unknown" (not read yet) | "locked" | "open"
//   choice    "unknown" (the role's account has not been read yet) | "unreadable" (the read failed) |
//             "none" (read: nothing is chosen) | "chosen" (read: one is, whether or not the wallet is open)
//   listed    "unknown" | "yes" | "no": the chosen account is among the open wallet's accounts
//   autoRelay, autoDefend   the relayer's node pushes headers / answers disputes on its own
//   oracleAuto              the node keeps the oracle's prices fresh on its own
//   access    the node's access to the operator's reserve wallet (zxmr_module's `expiry.state`):
//             "unknown" | "none" | "no_end" | "ok" | "soon" | "urgent" | "expired"
//   renewing  Renew was pressed on this page and its answer is on show
//   online    the app reaches its backend (the LEZ App is opened, the wallet watched, through it)
//   busy      a choice or a change of the role's account is under way
//   reading   a read of LEZ and the other modules is under way
//   opening   the LEZ App is being opened
//
// The answer:
//   step      "reading" | "unreadable" | "unlock" | "select" | "unlisted" | "authorise" | "ready"
//   hot       the node signs with the chosen account on its own (a hot wallet): the relayer while it
//             pushes or answers on its own, the oracle while it keeps prices fresh, the operator while
//             the node's access to the reserve is in force. The curator and the depositor sign on a click.
//   primary, secondary   { id: "" | "openLez" | "recheck" | "select", enabled, reason }
//   change    { enabled, reason }: the bar's Select account / Change button
//   access    the reserve access to say in the quiet line ("" for none)
//   reason (here and in each button): "" | "reading" | "locked" | "offline" | "busy" | "opening"
namespace zxmrsetup {

QJsonObject describe(const QJsonObject &facts);

// Whether `role` shows the node's access to the operator's reserve wallet (its page has the banner).
bool showsAccess(const QString &role);

}  // namespace zxmrsetup
