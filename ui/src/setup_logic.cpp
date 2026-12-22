#include "setup_logic.h"

namespace zxmrsetup {

namespace {

QString str(const QJsonObject &o, const char *key, const QString &fallback = QString())
{
    const QJsonValue v = o.value(QLatin1String(key));
    return v.isString() ? v.toString() : fallback;
}

bool flag(const QJsonObject &o, const char *key) { return o.value(QLatin1String(key)).toBool(false); }

QJsonObject button(const QString &id, bool enabled, const QString &reason)
{
    return QJsonObject{{QStringLiteral("id"), id},
                       {QStringLiteral("enabled"), id.isEmpty() ? false : enabled},
                       {QStringLiteral("reason"), id.isEmpty() ? QString() : (enabled ? QString() : reason)}};
}

bool needsPerson(const QString &access) { return access == QLatin1String("soon") || access == QLatin1String("urgent") || access == QLatin1String("expired"); }

}  // namespace

bool showsAccess(const QString &role) { return role != QLatin1String("user"); }

QJsonObject describe(const QJsonObject &facts)
{
    const QString role = str(facts, "role");
    const QString wallet = str(facts, "wallet", QStringLiteral("unknown"));
    const QString choice = str(facts, "choice", QStringLiteral("unknown"));
    const QString listed = str(facts, "listed", QStringLiteral("unknown"));
    const QString access = showsAccess(role) ? str(facts, "access", QStringLiteral("unknown")) : QStringLiteral("unknown");
    const bool online = flag(facts, "online");
    const bool busy = flag(facts, "busy");
    const bool reading = flag(facts, "reading");
    const bool opening = flag(facts, "opening");
    const bool renewing = showsAccess(role) && flag(facts, "renewing");
    const bool chosen = choice == QLatin1String("chosen");

    // The step: the first that is not done.
    QString step;
    if (choice == QLatin1String("unreadable")) step = QStringLiteral("unreadable");
    else if (choice == QLatin1String("unknown") || wallet == QLatin1String("unknown")) step = QStringLiteral("reading");
    else if (wallet == QLatin1String("locked")) step = QStringLiteral("unlock");
    else if (!chosen) step = QStringLiteral("select");
    else if (listed == QLatin1String("no")) step = QStringLiteral("unlisted");
    else if (needsPerson(access) || renewing) step = QStringLiteral("authorise");
    else step = QStringLiteral("ready");

    // Whether the node signs with the chosen account on its own.
    bool hot = false;
    if (chosen) {
        if (role == QLatin1String("relayer")) hot = flag(facts, "autoRelay") || flag(facts, "autoDefend");
        else if (role == QLatin1String("oracle")) hot = flag(facts, "oracleAuto");
        else if (role == QLatin1String("operator"))
            hot = access == QLatin1String("no_end") || access == QLatin1String("ok") || access == QLatin1String("soon") || access == QLatin1String("urgent");
    }

    // Why the bar's Select / Change cannot be pressed.
    QString changeReason;
    if (step == QLatin1String("reading") || step == QLatin1String("unreadable")) changeReason = QStringLiteral("reading");
    else if (step == QLatin1String("unlock")) changeReason = QStringLiteral("locked");
    else if (!online) changeReason = QStringLiteral("offline");
    else if (busy) changeReason = QStringLiteral("busy");

    QJsonObject primary = button(QString(), false, QString()), secondary = primary;
    if (step == QLatin1String("unreadable")) {
        primary = button(QStringLiteral("recheck"), !reading, QStringLiteral("reading"));
    } else if (step == QLatin1String("unlock")) {
        primary = button(QStringLiteral("openLez"), online && !opening, opening ? QStringLiteral("opening") : QStringLiteral("offline"));
        secondary = button(QStringLiteral("recheck"), !reading, QStringLiteral("reading"));
    } else if (step == QLatin1String("select") || step == QLatin1String("unlisted")) {
        primary = button(QStringLiteral("select"), changeReason.isEmpty(), changeReason);
        if (step == QLatin1String("unlisted")) secondary = button(QStringLiteral("openLez"), online && !opening, opening ? QStringLiteral("opening") : QStringLiteral("offline"));
    }
    // "authorise" and "ready": the access banner's own Renew and Check; no button of this block's.

    // The access in the quiet line: said when it is no step of its own (the operator's own page, always;
    // another role's only when it needs the person).
    QString line;
    if (showsAccess(role) && step != QLatin1String("authorise")) {
        if (role == QLatin1String("operator")) {
            if (access == QLatin1String("ok") || access == QLatin1String("no_end") || needsPerson(access)) line = access;
        } else if (needsPerson(access)) {
            line = access;
        }
    }

    return QJsonObject{{QStringLiteral("step"), step},
                       {QStringLiteral("hot"), hot},
                       {QStringLiteral("primary"), primary},
                       {QStringLiteral("secondary"), secondary},
                       {QStringLiteral("change"), QJsonObject{{QStringLiteral("enabled"), changeReason.isEmpty()}, {QStringLiteral("reason"), changeReason}}},
                       {QStringLiteral("access"), line}};
}

}  // namespace zxmrsetup
