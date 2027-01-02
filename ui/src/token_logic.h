#pragma once

#include <QJsonObject>
#include <QString>

// Showing a market's zXMR in the LEZ App. LEZ has no list of the tokens an account holds, so the LEZ App is told
// of each one, by the intent `lez.tokens.watch`; the person approves it there. The chain is named as for
// `lez.accounts.select` (select_logic.h).
//
//   params: { purpose, token: { schema: "lez.token.v1", chain: "lez:<network>", definition, program,
//             holdingProgram (64 hex digits each), symbol, decimals } }
//   answer: { state: "done" }, or an error of intents_module's: `failed` (the LEZ App is on another chain, or there
//           is no such token on it), `bad_request`, `cancelled`, `timeout`, `unavailable` (nothing provides the intent).
// Qt Core alone: tests/backend/token_logic_test.cpp.
namespace zxmrtoken {

QString intent();

struct Token {
    QString symbol, definition, tokenProgram, ataProgram;
};

// The view's `{ symbol, definition, tokenProgram, ataProgram }` (zxmr_module's token record). "" when it is whole,
// else why it cannot be asked about, in words; `out` holds what was there either way.
QString readToken(const QString &json, Token *out);

// `network`: the LEZ network's name (zxmrselect::lezNetwork).
QJsonObject params(const Token &token, const QString &network);

// For `lezTokenJson`: { definition, state: "asking" | "listed" | "cancelled" | "failed" | "no_app", text }.
// `definition` says which token it is about; `text` is the whole sentence to show.
QJsonObject asking(const Token &token);
QJsonObject failed(const Token &token, const QString &why);
QJsonObject answered(const Token &token, const QString &network, bool ok, const QJsonObject &data, const QString &error);

}  // namespace zxmrtoken
