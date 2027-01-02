#include "select_logic.h"

#include <QJsonArray>
#include <QObject>
#include <QRegularExpression>
#include <QVariantMap>
#include <algorithm>
#include <cstring>
#include <utility>

namespace zxmrselect {

namespace {

const char kAlphabet[] = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

QString base58(const QByteArray &bytes)
{
    // Big-endian base-256 to base-58 by repeated division.
    QByteArray digits;  // base 58, least significant first
    for (unsigned char b : bytes) {
        int carry = b;
        for (int i = 0; i < digits.size(); ++i) {
            carry += static_cast<unsigned char>(digits[i]) * 256;
            digits[i] = static_cast<char>(carry % 58);
            carry /= 58;
        }
        while (carry > 0) {
            digits.append(static_cast<char>(carry % 58));
            carry /= 58;
        }
    }
    QString out;
    for (unsigned char b : bytes) {
        if (b != 0) break;
        out.append(QLatin1Char('1'));
    }
    for (int i = digits.size() - 1; i >= 0; --i) out.append(QLatin1Char(kAlphabet[static_cast<unsigned char>(digits[i])]));
    return out;
}

QByteArray unbase58(const QString &text, bool *ok)
{
    *ok = false;
    QByteArray bytes;  // base 256, least significant first
    for (const QChar c : text) {
        const char *p = c.unicode() < 128 ? strchr(kAlphabet, c.toLatin1()) : nullptr;
        if (!p || c.isNull()) return {};
        int carry = static_cast<int>(p - kAlphabet);
        for (int i = 0; i < bytes.size(); ++i) {
            carry += static_cast<unsigned char>(bytes[i]) * 58;
            bytes[i] = static_cast<char>(carry & 0xff);
            carry >>= 8;
        }
        while (carry > 0) {
            bytes.append(static_cast<char>(carry & 0xff));
            carry >>= 8;
        }
    }
    int zeros = 0;
    while (zeros < text.size() && text.at(zeros) == QLatin1Char('1')) ++zeros;
    QByteArray out(zeros, '\0');
    for (int i = bytes.size() - 1; i >= 0; --i) out.append(bytes[i]);
    *ok = true;
    return out;
}

bool isHexId(const QString &s)
{
    if (s.size() != 64) return false;
    for (const QChar c : s)
        if (!((c >= QLatin1Char('0') && c <= QLatin1Char('9')) || (c >= QLatin1Char('a') && c <= QLatin1Char('f')) ||
              (c >= QLatin1Char('A') && c <= QLatin1Char('F'))))
            return false;
    return true;
}

// The LEZ App's name for an account that has none: "Account " and the first 4 characters of its address.
QString defaultName(const QString &hex)
{
    return QStringLiteral("Account %1").arg(base58(QByteArray::fromHex(hex.toLatin1())).left(4));
}

// An address as the LEZ App shortens it: the first 6 and the last 4 characters, "7VDm7Y…oain".
QString shortened(const QString &address)
{
    return address.size() <= 11 ? address : address.left(6) + QChar(0x2026) + address.right(4);
}

QString shortOf(const QString &hex)
{
    return shortened(base58(QByteArray::fromHex(hex.toLatin1())));
}

QString refOf(const QString &network, const QString &hex)
{
    return chain(network) + QLatin1Char(':') + base58(QByteArray::fromHex(hex.toLatin1()));
}

}  // namespace

QString lezNetwork(const QString &sequencerAddr, const QString &moneroNetwork)
{
    // The sequencers the LEZ App's metadata.json lists (lez_networks), and the one it calls Local.
    const auto bare = [](QString url) {
        url = url.trimmed();
        while (url.endsWith(QLatin1Char('/'))) url.chop(1);
        return url;
    };
    const QString a = bare(sequencerAddr);
    if (a.isEmpty()) return moneroNetwork.trimmed().toLower() == QLatin1String("regtest") ? QStringLiteral("local") : QStringLiteral("testnet");
    if (a == QLatin1String("https://testnet.lez.logos.co")) return QStringLiteral("testnet");
    if (a == QLatin1String("http://46.225.45.199:3040")) return QStringLiteral("devnet");
    if (a == QLatin1String("http://127.0.0.1:3040")) return QStringLiteral("local");
    return QStringLiteral("custom");
}

QString chain(const QString &network)
{
    return QStringLiteral("lez:") + (network.trimmed().isEmpty() ? QStringLiteral("local") : network.trimmed().toLower());
}

QString intent() { return QStringLiteral("lez.accounts.select"); }

QString recipientRole() { return QStringLiteral("recipient"); }

bool takesPrivate(const QString &role) { return role == QLatin1String("user"); }

QJsonObject request(const QString &network, bool privateToo)
{
    QJsonArray kinds{QStringLiteral("public")};
    if (privateToo) kinds.append(QStringLiteral("private"));
    QJsonObject effect{{QStringLiteral("schema"), QStringLiteral("lez.accounts.v1")},
                       {QStringLiteral("chain"), chain(network)},
                       {QStringLiteral("kinds"), kinds},
                       {QStringLiteral("count"), QStringLiteral("one")}};
    // A wallet may name a private account by a handle instead, which zXMR can't act as.
    if (privateToo) effect.insert(QStringLiteral("id"), QStringLiteral("account"));
    return effect;
}

QJsonObject params(const QString &role, const QString &network)
{
    // At most 256 characters, in the requester's words.
    const QString purpose = role == recipientRole()
        ? QObject::tr("Choose the LEZ account to send zXMR to.")
        : QObject::tr("Choose the LEZ account the %1 acts as in zXMR: it signs and pays for what the %1 does.").arg(role);
    return QJsonObject{{QStringLiteral("purpose"), purpose.left(256)}, {QStringLiteral("effect"), request(network, takesPrivate(role))}};
}

bool noProvider(bool ok, const QString &error)
{
    return !ok && (error == QLatin1String("unavailable") || error == QLatin1String("not_declared"));
}

bool fallsBack(bool ok, const QString &error)
{
    return noProvider(ok, error) || (!ok && (error == QLatin1String("failed") || error == QLatin1String("bad_request")));
}

QString fallbackNote(const QString &error, const QString &chain)
{
    if (error == QLatin1String("unavailable") || error == QLatin1String("not_declared")) return {};
    return QObject::tr("Your LEZ wallet could not offer an account for %1 (%2), so these are its accounts, listed here.").arg(chain, error);
}

QJsonObject answer(const QString &network, const QVariantList &rows, int limit, bool privateToo)
{
    QJsonArray publics, privates;
    for (const QVariant &v : rows) {
        const QVariantMap row = v.toMap();
        const QString hex = row.value(QStringLiteral("account_id")).toString().toLower();
        if (!isHexId(hex)) continue;
        const bool isPrivate = !row.value(QStringLiteral("is_public")).toBool();
        QJsonArray &accounts = isPrivate ? privates : publics;
        if (accounts.size() >= limit) continue;
        QString label = row.value(QStringLiteral("label")).toString().trimmed();
        if (label.isEmpty()) label = row.value(QStringLiteral("name")).toString().trimmed();
        if (label.isEmpty()) label = defaultName(hex);
        QJsonObject entry{{QStringLiteral("ref"), refOf(network, hex)},
                          {QStringLiteral("kind"), isPrivate ? QStringLiteral("private") : QStringLiteral("public")},
                          {QStringLiteral("label"), label},
                          {QStringLiteral("short"), shortOf(hex)}};
        const QString unusable = isPrivate && !privateToo ? QObject::tr("zXMR can't act from a private account for this yet.")
                                                          : row.value(QStringLiteral("unusable")).toString();
        if (!unusable.isEmpty()) entry.insert(QStringLiteral("unusable"), unusable);
        accounts.append(entry);
    }
    for (const QJsonValue &p : std::as_const(privates)) publics.append(p);
    return QJsonObject{{QStringLiteral("state"), QStringLiteral("done")}, {QStringLiteral("accounts"), publics}};
}

QString address(const QString &hex)
{
    return isHexId(hex) ? base58(QByteArray::fromHex(hex.toLatin1())) : QString();
}

QString labelText(const QStringList &labels)
{
    QStringList kept;
    for (const QString &l : labels)
        if (!l.trimmed().isEmpty()) kept.append(l.trimmed());
    return kept.join(QStringLiteral(", "));
}

QString accountOfRef(const QString &network, const QString &ref)
{
    const QString r = ref.trimmed();
    if (isHexId(r)) return r.toLower();
    const QString prefix = chain(network) + QLatin1Char(':');
    if (!r.startsWith(prefix)) return {};
    bool ok = false;
    const QByteArray id = unbase58(r.mid(prefix.size()), &ok);
    return ok && id.size() == 32 ? QString::fromLatin1(id.toHex()) : QString();
}

QString accountOfCaip10(const QString &network, const QString &ref, QString *error)
{
    // CAIP-10: <namespace>:<reference>:<address>, with the grammar of CAIP-2 for the first two.
    static const QRegularExpression shape(QStringLiteral("^([-a-z0-9]{3,8}):([-_a-zA-Z0-9]{1,32}):([1-9A-HJ-NP-Za-km-z]{1,128})$"));
    const QRegularExpressionMatch m = shape.match(ref);
    if (!m.hasMatch() || ref.size() > 128) {
        *error = QObject::tr("\"%1\" is not a CAIP-10 account (<chain>:<address>).").arg(ref.left(60));
        return {};
    }
    const QString theirs = m.captured(1) + QLatin1Char(':') + m.captured(2);
    if (theirs != chain(network)) {
        *error = QObject::tr("It is an account of %1, and this is %2.").arg(theirs, chain(network));
        return {};
    }
    bool ok = false;
    const QByteArray id = unbase58(m.captured(3), &ok);
    if (!ok || id.size() != 32) {
        *error = QObject::tr("\"%1\" is not an account address (32 bytes in base58).").arg(m.captured(3).left(60));
        return {};
    }
    error->clear();
    return QString::fromLatin1(id.toHex());
}

Receipt readReceipt(const QString &network, const QJsonObject &data, bool one, bool fromWallet, bool privateToo)
{
    Receipt r;
    const auto refuse = [&r](const QString &why) {
        r.accounts = QJsonArray();
        r.error = why;
        return r;
    };
    if (fromWallet && data.value(QStringLiteral("state")).toString() != QLatin1String("done"))
        return refuse(QObject::tr("The wallet's answer is not a finished one (state %1).").arg(data.value(QStringLiteral("state")).toString()));
    if (!data.value(QStringLiteral("accounts")).isArray()) return refuse(QObject::tr("The wallet's answer names no accounts."));
    int privates = 0;
    QStringList seen;
    for (const QJsonValue &v : data.value(QStringLiteral("accounts")).toArray()) {
        if (!v.isObject()) return refuse(QObject::tr("The wallet's answer has an account that is not one."));
        const QJsonObject e = v.toObject();
        const QString kind = e.value(QStringLiteral("kind")).toString();
        const bool isPrivate = kind == QLatin1String("private");
        if (isPrivate && fromWallet && !privateToo) {
            ++privates;
            continue;
        }
        if (!isPrivate && kind != QLatin1String("public")) return refuse(QObject::tr("The wallet's answer has an account of a kind zXMR does not know (%1).").arg(kind.left(20)));
        const QString ref = e.value(QStringLiteral("ref")).toString();
        QString why;
        const QString hex = accountOfCaip10(network, ref, &why);
        if (hex.isEmpty()) return refuse(QObject::tr("The wallet's answer has an account zXMR cannot use. %1").arg(why));
        if (seen.contains(hex)) return refuse(QObject::tr("The wallet's answer names the same account twice."));
        seen.append(hex);
        QString label = e.value(QStringLiteral("label")).toString().trimmed();
        if (label.isEmpty()) label = defaultName(hex);
        QJsonObject read{{QStringLiteral("ref"), ref}, {QStringLiteral("kind"), kind}, {QStringLiteral("label"), label.left(128)},
                         {QStringLiteral("short"), shortOf(hex)}};
        // zXMR's own word for its own list, never a wallet's.
        const QString unusable = fromWallet ? QString() : e.value(QStringLiteral("unusable")).toString();
        if (!unusable.isEmpty()) read.insert(QStringLiteral("unusable"), unusable);
        r.accounts.append(read);
    }
    if (privates > 0)
        r.note = QObject::tr("zXMR can't act from a private account for this yet: %n private account(s) the wallet named were ignored.", nullptr, privates);
    if (r.accounts.isEmpty())
        return refuse(privates > 0 ? QObject::tr("The wallet named only private accounts, and zXMR can't act from a private account for this yet: choose a public one.")
                                   : QObject::tr("The wallet named no account."));
    if (one && r.accounts.size() > 1)
        return refuse(QObject::tr("One account was asked for and the wallet named %1: zXMR cannot tell which the person chose, so it takes none.").arg(r.accounts.size()));
    return r;
}

QStringList publicIds(const QVariantList &rows)
{
    QStringList ids;
    for (const QVariant &v : rows) {
        const QVariantMap row = v.toMap();
        const QString hex = row.value(QStringLiteral("account_id")).toString().toLower();
        if (row.value(QStringLiteral("is_public")).toBool() && isHexId(hex)) ids.append(hex);
    }
    return ids;
}

QVariantList withUnusable(const QVariantList &rows, const QJsonObject &why)
{
    QVariantList usable, rest;
    for (const QVariant &v : rows) {
        QVariantMap row = v.toMap();
        const QString text = why.value(row.value(QStringLiteral("account_id")).toString().toLower()).toString();
        if (!text.isEmpty()) row.insert(QStringLiteral("unusable"), text);
        (text.isEmpty() ? usable : rest).append(row);
    }
    return usable + rest;
}

bool holds(const QVariantList &rows, const QString &hex, bool isPrivate)
{
    for (const QVariant &v : rows) {
        const QVariantMap row = v.toMap();
        if (row.value(QStringLiteral("is_public")).toBool() != isPrivate && row.value(QStringLiteral("account_id")).toString().compare(hex, Qt::CaseInsensitive) == 0)
            return true;
    }
    return false;
}

QJsonObject asking(const QString &role, const QString &network, const QString &via, const QString &note)
{
    return QJsonObject{{QStringLiteral("role"), role},
                       {QStringLiteral("state"), QStringLiteral("asking")},
                       {QStringLiteral("via"), via},
                       {QStringLiteral("note"), note},
                       {QStringLiteral("request"), request(network, takesPrivate(role))},
                       {QStringLiteral("error"), QString()}};
}

QString titleOf(const QString &kind)
{
    if (kind == QLatin1String("timeout")) return QObject::tr("The LEZ wallet didn't answer");
    if (kind == QLatin1String("unread")) return QObject::tr("The LEZ wallet's accounts could not be read");
    if (kind == QLatin1String("empty")) return QObject::tr("No account to choose from");
    return QObject::tr("The account could not be selected");
}

static QString readKind(const QString &code)
{
    return code == QLatin1String("timeout") ? QStringLiteral("timeout") : QStringLiteral("unread");
}

static QString readError(const QString &code)
{
    if (code == QLatin1String("timeout")) return QObject::tr("It is probably busy with a transaction, such as a header push. zXMR tries again every few seconds.");
    if (code.isEmpty()) return QObject::tr("Check again in a moment.");
    return QObject::tr("Error: %1. Check again in a moment.").arg(code);
}

QJsonObject choosing(const QString &role, const QString &network, const QVariantList &rows, bool readFailed, const QString &error,
                     const QString &note, const QString &code)
{
    QJsonObject out{{QStringLiteral("role"), role}, {QStringLiteral("via"), QStringLiteral("zxmr")}, {QStringLiteral("note"), note},
                    {QStringLiteral("request"), request(network, takesPrivate(role))}};
    // The fallback's own answer is read as a wallet's receipt is.
    const bool privateToo = takesPrivate(role);
    const QJsonArray accounts = readReceipt(network, answer(network, rows, 24, privateToo), false, false, privateToo).accounts;
    const bool someFit = std::any_of(accounts.begin(), accounts.end(), [privateToo](const QJsonValue &v) {
        return privateToo || v.toObject().value(QStringLiteral("kind")).toString() == QLatin1String("public");
    });
    out.insert(QStringLiteral("accounts"), accounts);
    // A failed read is read again in place (`retry`): the failure's `kind` and `title` say which it was.
    if (readFailed) {
        const QString kind = readKind(code);
        out.insert(QStringLiteral("state"), QStringLiteral("failed"));
        out.insert(QStringLiteral("kind"), kind);
        out.insert(QStringLiteral("title"), titleOf(kind));
        out.insert(QStringLiteral("retry"), true);
        out.insert(QStringLiteral("error"), error.isEmpty() ? readError(code) : error);
    } else if (rows.isEmpty()) {
        // lez_core answers an empty list while no wallet is unlocked.
        out.insert(QStringLiteral("state"), QStringLiteral("failed"));
        out.insert(QStringLiteral("kind"), QStringLiteral("empty"));
        out.insert(QStringLiteral("title"), titleOf(QStringLiteral("empty")));
        out.insert(QStringLiteral("retry"), true);
        out.insert(QStringLiteral("error"), QStringLiteral("The LEZ wallet is locked or has no account: unlock it in the LEZ App, then select again."));
    } else if (!someFit) {
        out.insert(QStringLiteral("state"), QStringLiteral("failed"));
        out.insert(QStringLiteral("kind"), QStringLiteral("empty"));
        out.insert(QStringLiteral("title"), titleOf(QStringLiteral("empty")));
        out.insert(QStringLiteral("retry"), true);
        out.insert(QStringLiteral("error"), QStringLiteral("The LEZ wallet has no public account: make one in the LEZ App, then select again."));
    } else {
        out.insert(QStringLiteral("state"), QStringLiteral("choosing"));
        out.insert(QStringLiteral("error"), QString());
    }
    return out;
}

QJsonObject picked(const QString &role, const QString &network, const QJsonArray &offered, const QString &ref, const QString &via,
                   const QString &note)
{
    QJsonObject out{{QStringLiteral("role"), role}, {QStringLiteral("via"), via}};
    QJsonObject entry;
    for (const QJsonValue &v : offered)
        if (v.toObject().value(QStringLiteral("ref")).toString() == ref && v.toObject().value(QStringLiteral("unusable")).toString().isEmpty())
            entry = v.toObject();
    // Only a CAIP-10 account of this chain that was offered: the hex of an id is not a ref here.
    QString why;
    const QString account = entry.isEmpty() ? QString() : accountOfCaip10(network, ref, &why);
    if (account.isEmpty()) {
        out.insert(QStringLiteral("state"), QStringLiteral("failed"));
        out.insert(QStringLiteral("error"), QStringLiteral("That account was not one the LEZ wallet offered."));
        return out;
    }
    const QJsonObject kept{{QStringLiteral("ref"), ref}, {QStringLiteral("kind"), entry.value(QStringLiteral("kind"))},
                           {QStringLiteral("label"), entry.value(QStringLiteral("label")).toString()}};
    out.insert(QStringLiteral("state"), QStringLiteral("ok"));
    // Still listed, as it was offered (with its short address), while the person reads what the change does.
    out.insert(QStringLiteral("accounts"), QJsonArray{entry});
    out.insert(QStringLiteral("account"), account);
    out.insert(QStringLiteral("ref"), ref);
    out.insert(QStringLiteral("kind"), kept.value(QStringLiteral("kind")));
    out.insert(QStringLiteral("label"), kept.value(QStringLiteral("label")));
    out.insert(QStringLiteral("entry"), kept);
    out.insert(QStringLiteral("note"), note);
    out.insert(QStringLiteral("error"), QString());
    return out;
}

QJsonObject cancelled(const QString &role)
{
    return QJsonObject{{QStringLiteral("role"), role}, {QStringLiteral("state"), QStringLiteral("cancelled")}, {QStringLiteral("error"), QString()}};
}

QJsonObject refused(const QString &role, const QString &error)
{
    if (error == QLatin1String("cancelled")) return cancelled(role);
    QString words;
    const QString kind = error == QLatin1String("timeout") ? QStringLiteral("timeout") : QStringLiteral("refused");
    if (error == QLatin1String("timeout"))
        words = QObject::tr("It may be busy with a transaction. Select the account again in a moment.");
    else if (error == QLatin1String("bad_request"))
        words = QObject::tr("The LEZ wallet refused the request (bad_request): it does not serve this chain, or does not take the request. Nothing was chosen.");
    else
        words = QObject::tr("The LEZ wallet could not offer an account (%1). Select the account again.").arg(error.isEmpty() ? QStringLiteral("failed") : error);
    return failed(role, words, kind);
}

QJsonObject failed(const QString &role, const QString &error, const QString &kind, bool retry)
{
    return QJsonObject{{QStringLiteral("role"), role}, {QStringLiteral("via"), QStringLiteral("wallet")}, {QStringLiteral("state"), QStringLiteral("failed")},
                       {QStringLiteral("kind"), kind}, {QStringLiteral("title"), titleOf(kind)}, {QStringLiteral("retry"), retry},
                       {QStringLiteral("error"), error}};
}

QJsonObject unreadAccounts(const QString &role, const QString &code)
{
    const QString kind = readKind(code);
    return failed(role, readError(code), kind, true);
}

bool needsWallet(const QJsonObject &selection)
{
    const QString state = selection.value(QStringLiteral("state")).toString();
    if (state == QLatin1String("failed")) return selection.value(QStringLiteral("retry")).toBool();
    return state == QLatin1String("asking") || state == QLatin1String("choosing") || state == QLatin1String("ok");
}

QJsonObject retrying(const QJsonObject &failedState)
{
    QJsonObject out = failedState;
    out.insert(QStringLiteral("retrying"), true);
    return out;
}

}  // namespace zxmrselect
