#include "time_logic.h"

#include <QDateTime>
#include <QMutex>
#include <QMutexLocker>
#include <QTimeZone>

namespace zxmrtime {

namespace {

QMutex lock;
QString setting;

QTimeZone resolve(const QString &s)
{
    const QString t = s.trimmed();
    if (t.isEmpty() || t.compare(QStringLiteral("local"), Qt::CaseInsensitive) == 0) return QTimeZone::systemTimeZone();
    if (t.compare(QStringLiteral("utc"), Qt::CaseInsensitive) == 0) return QTimeZone::utc();
    const QTimeZone named(t.toUtf8());
    return named.isValid() ? named : QTimeZone::systemTimeZone();
}

// "+05:45", "-03:30".
QString offsetText(int seconds)
{
    const int minutes = qAbs(seconds) / 60;
    return QStringLiteral("%1%2:%3")
        .arg(seconds < 0 ? QLatin1Char('-') : QLatin1Char('+'))
        .arg(minutes / 60, 2, 10, QLatin1Char('0'))
        .arg(minutes % 60, 2, 10, QLatin1Char('0'));
}

bool lettered(const QString &s)
{
    if (s.size() < 2) return false;
    for (const QChar c : s)
        if (c.unicode() > 127 || !c.isLetter()) return false;
    return true;
}

}  // namespace

void setZone(const QString &s)
{
    QMutexLocker guard(&lock);
    setting = s;
}

QString zone()
{
    QMutexLocker guard(&lock);
    return setting;
}

QString moment(qint64 secs)
{
    static const char *const months[] = {"Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"};
    const QTimeZone tz = resolve(zone());
    const QDateTime utc = QDateTime::fromSecsSinceEpoch(secs, QTimeZone::utc());
    const QDateTime t = utc.toTimeZone(tz);
    const QString abbreviation = tz.abbreviation(utc);
    return QStringLiteral("%1 %2 %3, %4:%5 %6")
        .arg(t.date().day())
        .arg(QLatin1String(months[t.date().month() - 1]))
        .arg(t.date().year())
        .arg(t.time().hour(), 2, 10, QLatin1Char('0'))
        .arg(t.time().minute(), 2, 10, QLatin1Char('0'))
        .arg(lettered(abbreviation) ? abbreviation : offsetText(tz.offsetFromUtc(utc)));
}

}  // namespace zxmrtime
