#include "effect_logic.h"

#include <algorithm>
#include <cmath>
#include <utility>
#include <vector>

#include <QByteArray>
#include <QCryptographicHash>
#include <QJsonArray>

namespace zxmreffect {

namespace {

void head(QByteArray &out, int major, quint64 n)
{
    const char m = static_cast<char>(major << 5);
    if (n < 24) {
        out.append(static_cast<char>(m | static_cast<char>(n)));
        return;
    }
    const int bytes = n <= 0xff ? 1 : n <= 0xffff ? 2 : n <= 0xffffffffULL ? 4 : 8;
    out.append(static_cast<char>(m | (bytes == 1 ? 24 : bytes == 2 ? 25 : bytes == 4 ? 26 : 27)));
    for (int i = bytes - 1; i >= 0; --i) out.append(static_cast<char>((n >> (8 * i)) & 0xff));
}

void text(QByteArray &out, const QString &s)
{
    const QByteArray u = s.toUtf8();
    head(out, 3, static_cast<quint64>(u.size()));
    out.append(u);
}

bool encode(QByteArray &out, const QJsonValue &v)
{
    switch (v.type()) {
    case QJsonValue::Null: out.append(static_cast<char>(0xf6)); return true;
    case QJsonValue::Bool: out.append(static_cast<char>(v.toBool() ? 0xf5 : 0xf4)); return true;
    case QJsonValue::String: text(out, v.toString()); return true;
    case QJsonValue::Double: {
        const double d = v.toDouble();
        if (std::floor(d) != d || std::fabs(d) > 9007199254740991.0) return false;
        if (d >= 0) head(out, 0, static_cast<quint64>(d));
        else head(out, 1, static_cast<quint64>(-d) - 1);
        return true;
    }
    case QJsonValue::Array: {
        const QJsonArray a = v.toArray();
        head(out, 4, static_cast<quint64>(a.size()));
        for (const QJsonValue &e : a)
            if (!encode(out, e)) return false;
        return true;
    }
    case QJsonValue::Object: {
        const QJsonObject o = v.toObject();
        // Keys sorted bytewise by their encoded form.
        std::vector<std::pair<QByteArray, QJsonValue>> entries;
        for (auto it = o.begin(); it != o.end(); ++it) {
            QByteArray k;
            text(k, it.key());
            entries.emplace_back(k, it.value());
        }
        std::sort(entries.begin(), entries.end(), [](const auto &a, const auto &b) {
            return std::lexicographical_compare(a.first.begin(), a.first.end(), b.first.begin(), b.first.end(),
                                                [](char x, char y) { return static_cast<unsigned char>(x) < static_cast<unsigned char>(y); });
        });
        head(out, 5, static_cast<quint64>(entries.size()));
        for (const auto &e : entries) {
            out.append(e.first);
            if (!encode(out, e.second)) return false;
        }
        return true;
    }
    default: return false;
    }
}

}  // namespace

QString digest(const QString &intent, const QJsonObject &effect)
{
    const QJsonArray record{QStringLiteral("logos.action.effect.v1"),
                            QJsonObject{{QStringLiteral("intent"), intent}, {QStringLiteral("effect"), effect}}};
    QByteArray bytes;
    if (!encode(bytes, record)) return QString();
    return QString::fromLatin1(QCryptographicHash::hash(bytes, QCryptographicHash::Sha256).toHex());
}

}  // namespace zxmreffect
