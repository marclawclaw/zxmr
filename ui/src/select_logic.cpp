#include "select_logic.h"

#include <QJsonArray>
#include <QVariantMap>
#include <cstring>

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

QString refOf(const QString &network, const QString &hex)
{
    return chain(network) + QLatin1Char(':') + base58(QByteArray::fromHex(hex.toLatin1()));
}

}  // namespace

QString chain(const QString &network)
{
    return QStringLiteral("lez:") + (network.trimmed().isEmpty() ? QStringLiteral("regtest") : network.trimmed().toLower());
}

QJsonObject request(const QString &network)
{
    return QJsonObject{{QStringLiteral("schema"), QStringLiteral("lez.accounts.v1")},
                       {QStringLiteral("chain"), chain(network)},
                       {QStringLiteral("kinds"), QJsonArray{QStringLiteral("public")}},
                       {QStringLiteral("count"), QStringLiteral("one")}};
}

QJsonObject answer(const QString &network, const QVariantList &rows, int limit)
{
    QJsonArray accounts;
    for (const QVariant &v : rows) {
        const QVariantMap row = v.toMap();
        const QString hex = row.value(QStringLiteral("account_id")).toString().toLower();
        if (!row.value(QStringLiteral("is_public")).toBool() || !isHexId(hex)) continue;
        if (accounts.size() >= limit) break;
        QString label = row.value(QStringLiteral("label")).toString().trimmed();
        if (label.isEmpty()) label = row.value(QStringLiteral("name")).toString().trimmed();
        if (label.isEmpty()) label = defaultName(hex);
        accounts.append(QJsonObject{{QStringLiteral("ref"), refOf(network, hex)},
                                    {QStringLiteral("kind"), QStringLiteral("public")},
                                    {QStringLiteral("label"), label}});
    }
    return QJsonObject{{QStringLiteral("accounts"), accounts}};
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

QJsonObject asking(const QString &role, const QString &network)
{
    return QJsonObject{{QStringLiteral("role"), role},
                       {QStringLiteral("state"), QStringLiteral("asking")},
                       {QStringLiteral("request"), request(network)},
                       {QStringLiteral("error"), QString()}};
}

QJsonObject choosing(const QString &role, const QString &network, const QVariantList &rows, bool readFailed, const QString &error)
{
    QJsonObject out{{QStringLiteral("role"), role}, {QStringLiteral("request"), request(network)}};
    const QJsonObject a = answer(network, rows);
    out.insert(QStringLiteral("accounts"), a.value(QStringLiteral("accounts")));
    if (readFailed) {
        out.insert(QStringLiteral("state"), QStringLiteral("failed"));
        out.insert(QStringLiteral("error"), error.isEmpty() ? QStringLiteral("The LEZ wallet's accounts could not be read.") : error);
    } else if (rows.isEmpty()) {
        // lez_core answers an empty list while no wallet is unlocked.
        out.insert(QStringLiteral("state"), QStringLiteral("failed"));
        out.insert(QStringLiteral("error"), QStringLiteral("The LEZ wallet is locked or has no account: unlock it in the LEZ App, then select again."));
    } else if (a.value(QStringLiteral("accounts")).toArray().isEmpty()) {
        out.insert(QStringLiteral("state"), QStringLiteral("failed"));
        out.insert(QStringLiteral("error"), QStringLiteral("The LEZ wallet has no public account: make one in the LEZ App, then select again."));
    } else {
        out.insert(QStringLiteral("state"), QStringLiteral("choosing"));
        out.insert(QStringLiteral("error"), QString());
    }
    return out;
}

QJsonObject picked(const QString &role, const QString &network, const QJsonArray &offered, const QString &ref)
{
    QJsonObject out{{QStringLiteral("role"), role}};
    bool wasOffered = false;
    for (const QJsonValue &v : offered)
        if (v.toObject().value(QStringLiteral("ref")).toString() == ref) wasOffered = true;
    const QString account = wasOffered ? accountOfRef(network, ref) : QString();
    if (account.isEmpty()) {
        out.insert(QStringLiteral("state"), QStringLiteral("failed"));
        out.insert(QStringLiteral("error"), QStringLiteral("That account was not one the LEZ wallet offered."));
        return out;
    }
    out.insert(QStringLiteral("state"), QStringLiteral("ok"));
    out.insert(QStringLiteral("account"), account);
    out.insert(QStringLiteral("ref"), ref);
    out.insert(QStringLiteral("error"), QString());
    return out;
}

QJsonObject cancelled(const QString &role)
{
    return QJsonObject{{QStringLiteral("role"), role}, {QStringLiteral("state"), QStringLiteral("cancelled")}, {QStringLiteral("error"), QString()}};
}

}  // namespace zxmrselect
