#pragma once

#include <QJsonObject>
#include <QString>

// The effect digest of the draft LIP 601's action-intents.md, which a requester checks a receipt's
// `effect` against: SHA-256(dCBOR(["logos.action.effect.v1", {"intent": intent, "effect": effect}])).
// Qt Core alone: tests/backend/share_logic_test.cpp.
namespace zxmreffect {

// In hex; "" when the effect holds a number that is not an integer.
QString digest(const QString &intent, const QJsonObject &effect);

}  // namespace zxmreffect
