// Selecting a LEZ account for a role (src/select_logic.h): the request and answer are the draft
// LIP 601's `lez.accounts.select`; the fallback builds the answer from lez_core's accounts, and a wallet's
// receipt is read by the same code.
#include <QtTest>

#include "select_logic.h"

using namespace zxmrselect;

namespace {
QVariantMap row(const QString &id, bool isPublic, const QString &label = QString()) {
    QVariantMap m{{QStringLiteral("account_id"), id}, {QStringLiteral("is_public"), isPublic}};
    if (!label.isEmpty()) m.insert(QStringLiteral("label"), label);
    return m;
}
const QString kA = QStringLiteral("2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0");
const QString kB = QStringLiteral("97dfd460abff6c41dd15d920eec9aba883d3756c6c1a165c0a72f2f90d4fa77f");

const QString kNet = QStringLiteral("regtest");
QString refA() { return QStringLiteral("lez:regtest:") + address(kA); }
QString refB() { return QStringLiteral("lez:regtest:") + address(kB); }
// The entries as a wallet names them carry no `short`: zXMR adds it (the address as the LEZ App cuts it) when it reads them.
QJsonArray withShort(QJsonArray list, const QStringList &shorts) {
    for (int i = 0; i < list.size(); ++i) {
        QJsonObject o = list.at(i).toObject();
        o.insert(QStringLiteral("short"), shorts.at(i));
        list[i] = o;
    }
    return list;
}
QJsonObject entry(const QString &ref, const QString &kind = QStringLiteral("public"), const QString &label = QString()) {
    QJsonObject e{{QStringLiteral("ref"), ref}, {QStringLiteral("kind"), kind}};
    if (!label.isEmpty()) e.insert(QStringLiteral("label"), label);
    return e;
}
// A wallet's receipt (LIP 601's action-intents: state, effect digest, disclosed, refs, and the profile's accounts).
QJsonObject receipt(const QJsonArray &accounts, const QString &state = QStringLiteral("done")) {
    return QJsonObject{{QStringLiteral("state"), state}, {QStringLiteral("effect"), QString(64, QLatin1Char('a'))},
                       {QStringLiteral("accounts"), accounts}, {QStringLiteral("disclosed"), QJsonArray()}, {QStringLiteral("refs"), QJsonArray()}};
}
}  // namespace

class SelectLogicTest : public QObject {
    Q_OBJECT
private slots:
    void the_request_is_one_public_account_of_the_chain() {
        QCOMPARE(request(QStringLiteral("regtest")),
                 (QJsonObject{{QStringLiteral("schema"), QStringLiteral("lez.accounts.v1")},
                              {QStringLiteral("chain"), QStringLiteral("lez:regtest")},
                              {QStringLiteral("kinds"), QJsonArray{QStringLiteral("public")}},
                              {QStringLiteral("count"), QStringLiteral("one")}}));
        QCOMPARE(chain(QStringLiteral(" Testnet ")), QStringLiteral("lez:testnet"));
        QCOMPARE(chain(QString()), QStringLiteral("lez:local"));
    }

    // A depositor may act as a private account, so its request names both kinds; no other role's does.
    void only_a_depositor_is_asked_for_either_kind() {
        const QJsonArray both{QStringLiteral("public"), QStringLiteral("private")}, one{QStringLiteral("public")};
        for (const QString &role : {QStringLiteral("user"), QStringLiteral("curator"), QStringLiteral("operator"), QStringLiteral("oracle"), QStringLiteral("relayer")}) {
            const QJsonArray kinds = params(role, kNet).value(QStringLiteral("effect")).toObject().value(QStringLiteral("kinds")).toArray();
            QCOMPARE(kinds, role == QLatin1String("user") ? both : one);
            QCOMPARE(asking(role, kNet).value(QStringLiteral("request")).toObject().value(QStringLiteral("kinds")).toArray(), kinds);
        }
    }

    // Every account is listed, the private ones after: a role that cannot act as one says why and takes none.
    void private_accounts_are_listed_and_greyed_where_zxmr_cannot_act_as_one() {
        const QVariantList rows{row(kB, false, QStringLiteral("Hidden")), row(kA, true)};
        const QJsonArray curator = choosing(QStringLiteral("curator"), kNet, rows, false, QString()).value(QStringLiteral("accounts")).toArray();
        QCOMPARE(curator.size(), 2);
        QCOMPARE(curator.at(0).toObject().value(QStringLiteral("ref")).toString(), refA());
        const QJsonObject hidden = curator.at(1).toObject();
        QCOMPARE(hidden.value(QStringLiteral("kind")).toString(), QStringLiteral("private"));
        QCOMPARE(hidden.value(QStringLiteral("unusable")).toString(), QStringLiteral("zXMR can't act from a private account for this yet."));
        QCOMPARE(picked(QStringLiteral("curator"), kNet, curator, refB()).value(QStringLiteral("state")).toString(), QStringLiteral("failed"));

        const QJsonArray user = choosing(QStringLiteral("user"), kNet, rows, false, QString()).value(QStringLiteral("accounts")).toArray();
        QVERIFY(!user.at(1).toObject().contains(QStringLiteral("unusable")));
        const QJsonObject ok = picked(QStringLiteral("user"), kNet, user, refB());
        QCOMPARE(ok.value(QStringLiteral("state")).toString(), QStringLiteral("ok"));
        QCOMPARE(ok.value(QStringLiteral("entry")).toObject(), entry(refB(), QStringLiteral("private"), QStringLiteral("Hidden")));
        // A wallet with private accounts alone serves a depositor.
        QCOMPARE(choosing(QStringLiteral("user"), kNet, {row(kB, false)}, false, QString()).value(QStringLiteral("state")).toString(), QStringLiteral("choosing"));
        // The wallet's own answer names one, which it must hold as a private account.
        const Receipt named = readReceipt(kNet, receipt({entry(refB(), QStringLiteral("private"))}), true, true, true);
        QCOMPARE(named.error, QString());
        QCOMPARE(named.accounts.at(0).toObject().value(QStringLiteral("kind")).toString(), QStringLiteral("private"));
        QVERIFY(holds(rows, kB, true));
        QVERIFY(!holds(rows, kA, true));
    }

    void the_answer_lists_public_accounts_as_caip10_refs_with_labels() {
        const QJsonArray accounts = answer(QStringLiteral("regtest"), {row(kA, true), row(kB, true, QStringLiteral("Main"))})
                                        .value(QStringLiteral("accounts")).toArray();
        QCOMPARE(accounts.size(), 2);
        const QJsonObject first = accounts.at(0).toObject();
        QCOMPARE(first.value(QStringLiteral("kind")).toString(), QStringLiteral("public"));
        QVERIFY(first.value(QStringLiteral("ref")).toString().startsWith(QStringLiteral("lez:regtest:")));
        // No name: the LEZ App's default, "Account " and the address's first 4 characters (never hex).
        QCOMPARE(first.value(QStringLiteral("label")).toString(), QStringLiteral("Account 3eHk"));
        QCOMPARE(accounts.at(1).toObject().value(QStringLiteral("label")).toString(), QStringLiteral("Main"));
        // A malformed id is no account.
        QCOMPARE(answer(QStringLiteral("regtest"), {row(QStringLiteral("zz"), true)}).value(QStringLiteral("accounts")).toArray().size(), 0);
    }

    // The names are the wallet's: lez_core's labels for each account, as the LEZ App joins them.
    void a_name_the_wallet_gave_is_the_label_and_the_order_is_the_wallets() {
        QVariantMap named = row(kB, true);
        named.insert(QStringLiteral("name"), labelText({QStringLiteral("Faucet"), QStringLiteral(" Main ")}));
        const QJsonArray accounts = answer(QStringLiteral("regtest"), {row(kA, true), named, row(kA.left(60) + QStringLiteral("0001"), true)})
                                        .value(QStringLiteral("accounts")).toArray();
        QCOMPARE(accounts.size(), 3);
        QCOMPARE(accounts.at(0).toObject().value(QStringLiteral("label")).toString(), QStringLiteral("Account 3eHk"));
        QCOMPARE(accounts.at(1).toObject().value(QStringLiteral("label")).toString(), QStringLiteral("Faucet, Main"));
        // Nothing in a label or a ref shows the account id's hex.
        for (const QJsonValue &a : accounts) {
            QVERIFY(!a.toObject().value(QStringLiteral("label")).toString().contains(kA.left(8)));
            QVERIFY(!a.toObject().value(QStringLiteral("ref")).toString().contains(kA.left(8)));
        }
        QCOMPARE(labelText({}), QString());
        QCOMPARE(labelText({QStringLiteral("  "), QStringLiteral("Relayer")}), QStringLiteral("Relayer"));
    }

    void an_address_is_the_base58_of_the_id() {
        QCOMPARE(address(kA), QStringLiteral("3eHkM3mWjutxbc3EQwnVQHyymDgbZfK4EhZRectK11jV"));
        QCOMPARE(address(kB), QStringLiteral("BDrX4t5P8ugz6x3e47B67hhVhMYpqucsqZKJdMtuHKUz"));
        QCOMPARE(address(QStringLiteral("zz")), QString());
        QCOMPARE(accountOfRef(QStringLiteral("regtest"), QStringLiteral("lez:regtest:") + address(kA)), kA);
    }

    void at_most_the_limit_are_offered() {
        QVariantList rows;
        for (int i = 0; i < 30; ++i) rows << row(QString::number(1000 + i).repeated(16).left(64), true);
        QCOMPARE(answer(QStringLiteral("regtest"), rows).value(QStringLiteral("accounts")).toArray().size(), 24);
        QCOMPARE(answer(QStringLiteral("regtest"), rows, 5).value(QStringLiteral("accounts")).toArray().size(), 5);
    }

    void who_to_send_to_is_not_asked_as_an_account_to_act_as() {
        const QString to = params(recipientRole(), QStringLiteral("local")).value(QStringLiteral("purpose")).toString();
        QCOMPARE(to, QStringLiteral("Choose the LEZ account to send zXMR to."));
        QVERIFY(params(QStringLiteral("user"), QStringLiteral("local")).value(QStringLiteral("purpose")).toString().contains(QStringLiteral("signs")));
    }

    void a_ref_gives_the_account_back_and_a_wrong_chain_gives_none() {
        for (const QString &net : {QStringLiteral("regtest"), QStringLiteral("testnet")}) {
            for (const QString &id : {kA, kB, QStringLiteral("00").repeated(32), QStringLiteral("00").repeated(3) + QStringLiteral("ff").repeated(29)}) {
                const QString ref = answer(net, {row(id, true)}).value(QStringLiteral("accounts")).toArray().at(0).toObject().value(QStringLiteral("ref")).toString();
                QCOMPARE(accountOfRef(net, ref), id);
            }
        }
        const QString ref = answer(QStringLiteral("regtest"), {row(kA, true)}).value(QStringLiteral("accounts")).toArray().at(0).toObject().value(QStringLiteral("ref")).toString();
        QCOMPARE(accountOfRef(QStringLiteral("testnet"), ref), QString());
        QCOMPARE(accountOfRef(QStringLiteral("regtest"), QStringLiteral("lez:regtest:0OIl")), QString());
        QCOMPARE(accountOfRef(QStringLiteral("regtest"), QStringLiteral("lez:regtest:2")), QString());
        QCOMPARE(accountOfRef(QStringLiteral("regtest"), QString()), QString());
        // A bare 64-character id is taken too, and read in lower case.
        QCOMPARE(accountOfRef(QStringLiteral("regtest"), kA.toUpper()), kA);
    }

    void the_known_base58_of_an_id_is_the_one_the_chain_uses() {
        const QString ref = answer(QStringLiteral("regtest"), {row(QStringLiteral("00").repeated(32), true)})
                                .value(QStringLiteral("accounts")).toArray().at(0).toObject().value(QStringLiteral("ref")).toString();
        // 32 zero bytes are 32 leading ones.
        QCOMPARE(ref, QStringLiteral("lez:regtest:") + QString(32, QLatin1Char('1')));
    }

    void an_empty_or_unreadable_wallet_says_what_to_do() {
        const QJsonObject locked = choosing(QStringLiteral("curator"), QStringLiteral("regtest"), {}, false, QString());
        QCOMPARE(locked.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QVERIFY(locked.value(QStringLiteral("error")).toString().contains(QStringLiteral("unlock it in the LEZ App")));
        const QJsonObject onlyPrivate = choosing(QStringLiteral("curator"), QStringLiteral("regtest"), {row(kA, false)}, false, QString());
        QCOMPARE(onlyPrivate.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QVERIFY(onlyPrivate.value(QStringLiteral("error")).toString().contains(QStringLiteral("no public account")));
        const QJsonObject broken = choosing(QStringLiteral("curator"), QStringLiteral("regtest"), {}, true, QStringLiteral("lez_core timed out"));
        QCOMPARE(broken.value(QStringLiteral("error")).toString(), QStringLiteral("lez_core timed out"));
        const QJsonObject ok = choosing(QStringLiteral("oracle"), QStringLiteral("regtest"), {row(kA, true)}, false, QString());
        QCOMPARE(ok.value(QStringLiteral("state")).toString(), QStringLiteral("choosing"));
        QCOMPARE(ok.value(QStringLiteral("role")).toString(), QStringLiteral("oracle"));
        QCOMPARE(ok.value(QStringLiteral("request")).toObject(), request(QStringLiteral("regtest")));
    }

    // A read that failed is said as what it was: no answer is a timeout, never "No account to choose from", which is only
    // for a wallet with nothing to offer. A read failure can be read again in place.
    void a_failed_read_is_titled_by_what_failed() {
        const QString role = QStringLiteral("curator"), net = QStringLiteral("regtest");
        const QJsonObject slow = choosing(role, net, {}, true, QString(), QString(), QStringLiteral("timeout"));
        QCOMPARE(slow.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QCOMPARE(slow.value(QStringLiteral("kind")).toString(), QStringLiteral("timeout"));
        QCOMPARE(slow.value(QStringLiteral("title")).toString(), QStringLiteral("The LEZ wallet didn't answer"));
        QCOMPARE(slow.value(QStringLiteral("error")).toString(), QStringLiteral("It is probably busy with a transaction, such as a header push. zXMR tries again every few seconds."));
        QCOMPARE(slow.value(QStringLiteral("retry")).toBool(), true);
        const QJsonObject other = choosing(role, net, {}, true, QString(), QString(), QStringLiteral("internal"));
        QCOMPARE(other.value(QStringLiteral("kind")).toString(), QStringLiteral("unread"));
        QCOMPARE(other.value(QStringLiteral("title")).toString(), QStringLiteral("The LEZ wallet's accounts could not be read"));
        QVERIFY(other.value(QStringLiteral("error")).toString().contains(QStringLiteral("internal")));
        QCOMPARE(other.value(QStringLiteral("retry")).toBool(), true);
        // The wallet was read and has nothing to offer: that is "no account to choose from".
        for (const QJsonObject &none : {choosing(role, net, {}, false, QString()), choosing(role, net, {row(kA, false)}, false, QString())}) {
            QCOMPARE(none.value(QStringLiteral("kind")).toString(), QStringLiteral("empty"));
            QCOMPARE(none.value(QStringLiteral("title")).toString(), QStringLiteral("No account to choose from"));
        }
        // No title but the empty wallet's says "No account to choose from".
        for (const QString &kind : {QStringLiteral("timeout"), QStringLiteral("unread"), QStringLiteral("refused")})
            QVERIFY(titleOf(kind) != titleOf(QStringLiteral("empty")));
        // The wallet's own answer: a timeout is one, and is read again by asking again, not in place.
        const QJsonObject asked = refused(role, QStringLiteral("timeout"));
        QCOMPARE(asked.value(QStringLiteral("kind")).toString(), QStringLiteral("timeout"));
        QCOMPARE(asked.value(QStringLiteral("retry")).toBool(), false);
        QCOMPARE(refused(role, QStringLiteral("failed")).value(QStringLiteral("kind")).toString(), QStringLiteral("refused"));
        // The account it named could not be checked, as lez_core did not answer.
        const QJsonObject unchecked = unreadAccounts(role, QStringLiteral("timeout"));
        QCOMPARE(unchecked.value(QStringLiteral("kind")).toString(), QStringLiteral("timeout"));
        QCOMPARE(unchecked.value(QStringLiteral("retry")).toBool(), true);
        QCOMPARE(unchecked.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
    }

    // "Check again" keeps what the dialog shows and says only that it is reading.
    void reading_again_keeps_the_failure_in_place() {
        const QJsonObject slow = choosing(QStringLiteral("user"), kNet, {}, true, QString(), QString(), QStringLiteral("timeout"));
        const QJsonObject again = retrying(slow);
        QCOMPARE(again.value(QStringLiteral("retrying")).toBool(), true);
        for (const QString &k : slow.keys()) QCOMPARE(again.value(k), slow.value(k));
        QVERIFY(!slow.contains(QStringLiteral("retrying")));
    }

    void only_an_offered_account_can_be_picked() {
        const QJsonArray offered = answer(QStringLiteral("regtest"), {row(kA, true)}).value(QStringLiteral("accounts")).toArray();
        const QString ref = offered.at(0).toObject().value(QStringLiteral("ref")).toString();
        const QJsonObject ok = picked(QStringLiteral("user"), QStringLiteral("regtest"), offered, ref);
        QCOMPARE(ok.value(QStringLiteral("state")).toString(), QStringLiteral("ok"));
        QCOMPARE(ok.value(QStringLiteral("account")).toString(), kA);
        QCOMPARE(ok.value(QStringLiteral("role")).toString(), QStringLiteral("user"));
        // It stays listed as it was offered: its label and its short address.
        QVERIFY(!offered.at(0).toObject().value(QStringLiteral("short")).toString().isEmpty());
        QCOMPARE(ok.value(QStringLiteral("accounts")).toArray(), offered);
        // One the wallet did not offer, even a real account.
        QCOMPARE(picked(QStringLiteral("user"), QStringLiteral("regtest"), offered, kB).value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QCOMPARE(picked(QStringLiteral("user"), QStringLiteral("regtest"), {}, ref).value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
    }

    void asking_and_cancelled_carry_the_role() {
        QCOMPARE(asking(QStringLiteral("operator"), QStringLiteral("regtest")).value(QStringLiteral("state")).toString(), QStringLiteral("asking"));
        QCOMPARE(cancelled(QStringLiteral("operator")).value(QStringLiteral("role")).toString(), QStringLiteral("operator"));
    }

    // ── the intent ──────────────────────────────────────────────────────

    void the_intent_carries_the_envelope_and_the_effect() {
        QCOMPARE(intent(), QStringLiteral("lez.accounts.select"));
        const QJsonObject p = params(QStringLiteral("operator"), kNet);
        QCOMPARE(p.keys().size(), 2);
        QCOMPARE(p.value(QStringLiteral("effect")).toObject(), request(kNet));
        const QString purpose = p.value(QStringLiteral("purpose")).toString();
        QVERIFY(!purpose.isEmpty() && purpose.size() <= 256);
        QVERIFY(purpose.contains(QStringLiteral("operator")));
        // The profile's effect: schema, chain, one.
        const QJsonObject e = p.value(QStringLiteral("effect")).toObject();
        QCOMPARE(e.value(QStringLiteral("schema")).toString(), QStringLiteral("lez.accounts.v1"));
        QCOMPARE(e.value(QStringLiteral("chain")).toString(), QStringLiteral("lez:regtest"));
        QCOMPARE(e.value(QStringLiteral("count")).toString(), QStringLiteral("one"));
    }

    void only_no_provider_falls_back_to_zxmrs_own_list() {
        QVERIFY(noProvider(false, QStringLiteral("unavailable")));
        QVERIFY(noProvider(false, QStringLiteral("not_declared")));
        // What the wallet answered is its answer, not a reason to ask around.
        for (const QString &e : {QStringLiteral("cancelled"), QStringLiteral("timeout"), QStringLiteral("failed"), QStringLiteral("bad_request")})
            QVERIFY(!noProvider(false, e));
        QVERIFY(!noProvider(true, QString()));
    }

    void a_wallets_refusal_is_said_and_a_cancel_is_a_cancel() {
        QCOMPARE(refused(QStringLiteral("user"), QStringLiteral("cancelled")), cancelled(QStringLiteral("user")));
        for (const QString &e : {QStringLiteral("timeout"), QStringLiteral("bad_request"), QStringLiteral("failed"), QString()}) {
            const QJsonObject f = refused(QStringLiteral("user"), e);
            QCOMPARE(f.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
            QVERIFY(!f.value(QStringLiteral("error")).toString().isEmpty());
        }
    }

    // ── a wallet's receipt ──────────────────────────────────────────────

    void a_valid_receipt_gives_the_public_account_with_its_label() {
        const Receipt r = readReceipt(kNet, receipt({entry(refA(), QStringLiteral("public"), QStringLiteral("Main"))}), true, true);
        QCOMPARE(r.error, QString());
        QCOMPARE(r.note, QString());
        QCOMPARE(r.accounts, withShort(QJsonArray{entry(refA(), QStringLiteral("public"), QStringLiteral("Main"))}, {QStringLiteral("3eHkM3\u202611jV")}));
        QString why;
        QCOMPARE(accountOfCaip10(kNet, refA(), &why), kA);
        QCOMPARE(why, QString());
    }

    void a_label_the_wallet_left_out_is_the_lez_apps_default() {
        const Receipt r = readReceipt(kNet, receipt({entry(refA()), entry(refB(), QStringLiteral("public"), QStringLiteral("   "))}), false, true);
        QCOMPARE(r.error, QString());
        QCOMPARE(r.accounts.at(0).toObject().value(QStringLiteral("label")).toString(), QStringLiteral("Account 3eHk"));
        QCOMPARE(r.accounts.at(1).toObject().value(QStringLiteral("label")).toString(), QStringLiteral("Account BDrX"));
    }

    // What the picker shows next to a label is the address cut as the LEZ App cuts it (6 and 4 characters), made
    // here: the view does not cut an address.
    void each_account_listed_has_its_short_address() {
        const Receipt r = readReceipt(kNet, receipt({entry(refA()), entry(refB())}), false, true);
        QCOMPARE(r.error, QString());
        QCOMPARE(r.accounts.at(0).toObject().value(QStringLiteral("short")).toString(), QString::fromUtf8("3eHkM3…11jV"));
        QCOMPARE(r.accounts.at(1).toObject().value(QStringLiteral("short")).toString(), QString::fromUtf8("BDrX4t…HKUz"));
    }

    // What zxmr_module says of the accounts that cannot sign is kept with them in the list, and they are no pick.
    void an_account_that_cannot_sign_is_listed_with_why_and_is_no_pick() {
        const QString role = QStringLiteral("oracle"), why = QStringLiteral("This is the bridge program's address.");
        const QVariantList rows{row(kA, true), row(kB, true), row(QStringLiteral("11").repeated(32), false)};
        QCOMPARE(publicIds(rows), (QStringList{kA, kB}));
        const QJsonArray offered = choosing(role, kNet, withUnusable(rows, QJsonObject{{kA, why}}), false, QString()).value(QStringLiteral("accounts")).toArray();
        QCOMPARE(offered.size(), 3);
        // After the ones that can, so that they never crowd those out of the list.
        QCOMPARE(offered.at(0).toObject().value(QStringLiteral("ref")).toString(), refB());
        QVERIFY(!offered.at(0).toObject().contains(QStringLiteral("unusable")));
        QCOMPARE(offered.at(1).toObject().value(QStringLiteral("unusable")).toString(), why);
        QCOMPARE(picked(role, kNet, offered, refA()).value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
        QCOMPARE(picked(role, kNet, offered, refB()).value(QStringLiteral("state")).toString(), QStringLiteral("ok"));
        // It is zXMR's own word: one in a wallet's receipt is not taken.
        QJsonObject e = entry(refA());
        e.insert(QStringLiteral("unusable"), why);
        QVERIFY(!readReceipt(kNet, receipt({e}), true, true).accounts.at(0).toObject().contains(QStringLiteral("unusable")));
    }

    void an_account_that_was_not_picked_is_refused() {
        // One was asked for: several means zXMR cannot tell which was picked, and takes none.
        const Receipt two = readReceipt(kNet, receipt({entry(refA()), entry(refB())}), true, true);
        QVERIFY(!two.error.isEmpty());
        QVERIFY(two.accounts.isEmpty());
        QVERIFY(two.error.contains(QStringLiteral("which the person chose")));
        // The same account twice is no pick either.
        QVERIFY(!readReceipt(kNet, receipt({entry(refA()), entry(refA())}), false, true).error.isEmpty());
        // No account is no pick.
        QVERIFY(!readReceipt(kNet, receipt({}), true, true).error.isEmpty());
        QVERIFY(!readReceipt(kNet, QJsonObject{{QStringLiteral("state"), QStringLiteral("done")}}, true, true).error.isEmpty());
    }

    void a_foreign_account_is_one_the_wallet_does_not_hold() {
        const QVariantList rows{row(kA, true), row(kB, false)};
        QVERIFY(holds(rows, kA));
        QVERIFY(holds(rows, kA.toUpper()));
        QVERIFY(!holds(rows, kB));  // a private account of the wallet is not a public one it holds
        QVERIFY(!holds(rows, QStringLiteral("11").repeated(32)));
        QVERIFY(!holds({}, kA));
        const QJsonObject f = failed(QStringLiteral("user"), QStringLiteral("not held"));
        QCOMPARE(f.value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
    }

    void a_malformed_caip10_is_refused() {
        const QString shortId = QStringLiteral("lez:regtest:") + address(kA).left(20);
        for (const QString &bad : {QString(), QStringLiteral("garbage"), QStringLiteral("lez:regtest"), QStringLiteral("lez:regtest:"),
                                   QStringLiteral("lez:regtest:0OIl0OIl"), shortId, address(kA), kA, QStringLiteral("lez:regtest:") + kA,
                                   QStringLiteral("lez::") + address(kA), QStringLiteral("lez:regtest:") + address(kA) + QStringLiteral(":x"),
                                   QStringLiteral("lez:reg test:") + address(kA), QStringLiteral(" ") + refA(),
                                   QStringLiteral("lez:regtest:") + QString(129, QLatin1Char('2'))}) {
            const Receipt r = readReceipt(kNet, receipt({entry(bad)}), true, true);
            QVERIFY2(!r.error.isEmpty(), qPrintable(bad));
            QVERIFY2(r.accounts.isEmpty(), qPrintable(bad));
            QString why;
            QCOMPARE(accountOfCaip10(kNet, bad, &why), QString());
            QVERIFY(!why.isEmpty());
        }
        // A 33-byte id is no account.
        const QString longId = QStringLiteral("lez:regtest:") + address(kA) + QStringLiteral("2");
        QVERIFY(!readReceipt(kNet, receipt({entry(longId)}), true, true).error.isEmpty());
    }

    void a_wrong_chain_is_refused_and_says_which() {
        for (const QString &chainOf : {QStringLiteral("lez:testnet"), QStringLiteral("eip155:1"), QStringLiteral("lez:Regtest"), QStringLiteral("bip122:regtest")}) {
            const QString ref = chainOf + QLatin1Char(':') + address(kA);
            const Receipt r = readReceipt(kNet, receipt({entry(ref)}), true, true);
            QVERIFY2(!r.error.isEmpty(), qPrintable(chainOf));
            QVERIFY2(r.error.contains(chainOf) && r.error.contains(QStringLiteral("lez:regtest")), qPrintable(r.error));
        }
        // The same ref is right on its own network.
        QVERIFY(readReceipt(QStringLiteral("testnet"), receipt({entry(QStringLiteral("lez:testnet:") + address(kA))}), true, true).error.isEmpty());
    }

    void a_private_account_is_ignored_with_a_note_and_alone_is_refused() {
        const Receipt mixed = readReceipt(kNet, receipt({entry(QStringLiteral("handle"), QStringLiteral("private")), entry(refA())}), true, true);
        QCOMPARE(mixed.error, QString());
        QCOMPARE(mixed.accounts.size(), 1);
        QVERIFY(mixed.note.contains(QStringLiteral("can't act from a private account")));
        const Receipt alone = readReceipt(kNet, receipt({entry(QStringLiteral("handle"), QStringLiteral("private"))}), true, true);
        QVERIFY(alone.error.contains(QStringLiteral("only private")));
        QVERIFY(alone.accounts.isEmpty());
    }

    void a_receipt_that_is_not_done_or_not_well_formed_is_refused() {
        QVERIFY(!readReceipt(kNet, receipt({entry(refA())}, QStringLiteral("accepted")), true, true).error.isEmpty());
        QVERIFY(!readReceipt(kNet, QJsonObject{{QStringLiteral("accounts"), QJsonArray{entry(refA())}}}, true, true).error.isEmpty());  // no state
        QVERIFY(!readReceipt(kNet, QJsonObject{{QStringLiteral("state"), QStringLiteral("done")}, {QStringLiteral("accounts"), QStringLiteral("x")}}, true, true).error.isEmpty());
        QVERIFY(!readReceipt(kNet, receipt({QJsonValue(QStringLiteral("lez:regtest:x"))}), true, true).error.isEmpty());
        QVERIFY(!readReceipt(kNet, receipt({entry(refA(), QStringLiteral("shielded"))}), true, true).error.isEmpty());
        QVERIFY(!readReceipt(kNet, receipt({QJsonObject{{QStringLiteral("kind"), QStringLiteral("public")}}}), true, true).error.isEmpty());  // no ref
    }

    // ── the LEZ network, not the Monero one ─────────────────────────────

    void the_lez_network_is_named_from_the_sequencer_as_the_lez_app_names_it() {
        const QString m = QStringLiteral("regtest");
        QCOMPARE(lezNetwork(QStringLiteral("https://testnet.lez.logos.co"), m), QStringLiteral("testnet"));
        QCOMPARE(lezNetwork(QStringLiteral(" https://testnet.lez.logos.co// "), m), QStringLiteral("testnet"));
        QCOMPARE(lezNetwork(QStringLiteral("http://46.225.45.199:3040/"), m), QStringLiteral("devnet"));
        QCOMPARE(lezNetwork(QStringLiteral("http://127.0.0.1:3040"), QStringLiteral("mainnet")), QStringLiteral("local"));
        // Any other sequencer is a custom network, whatever zXMR's Monero network is.
        QCOMPARE(lezNetwork(QStringLiteral("http://127.0.0.1:3041"), m), QStringLiteral("custom"));
        QCOMPARE(lezNetwork(QStringLiteral("http://localhost:3040"), m), QStringLiteral("custom"));
        QCOMPARE(lezNetwork(QStringLiteral("https://sequencer.example"), QStringLiteral("testnet")), QStringLiteral("custom"));
        // Not known: local on regtest, else testnet.
        QCOMPARE(lezNetwork(QString(), QStringLiteral("regtest")), QStringLiteral("local"));
        QCOMPARE(lezNetwork(QStringLiteral("  "), QStringLiteral(" Regtest ")), QStringLiteral("local"));
        for (const QString &n : {QStringLiteral("testnet"), QStringLiteral("stagenet"), QStringLiteral("mainnet"), QString()})
            QCOMPARE(lezNetwork(QString(), n), QStringLiteral("testnet"));
    }

    void the_request_names_the_lez_network_not_the_monero_one() {
        const QString net = lezNetwork(QStringLiteral("http://127.0.0.1:3040"), QStringLiteral("regtest"));
        QCOMPARE(request(net).value(QStringLiteral("chain")).toString(), QStringLiteral("lez:local"));
        QCOMPARE(params(QStringLiteral("user"), net).value(QStringLiteral("effect")).toObject().value(QStringLiteral("chain")).toString(), QStringLiteral("lez:local"));
        // A receipt of the LEZ App's network is read; the alias `lez:regtest` the LEZ App also serves is another chain here.
        QJsonObject r = receipt({entry(QStringLiteral("lez:local:") + address(kA))});
        QCOMPARE(readReceipt(net, r, true, true).error, QString());
        QVERIFY(!readReceipt(net, receipt({entry(refA())}), true, true).error.isEmpty());
    }

    // ── when the wallet could not serve ────────────────────────────────

    void a_wallet_that_could_not_serve_falls_back_to_the_own_list_and_a_cancel_does_not() {
        for (const QString &e : {QStringLiteral("unavailable"), QStringLiteral("not_declared"), QStringLiteral("failed"), QStringLiteral("bad_request")})
            QVERIFY2(fallsBack(false, e), qPrintable(e));
        // The person's cancel is final; a timeout is said; an answer is no reason to ask around.
        QVERIFY(!fallsBack(false, QStringLiteral("cancelled")));
        QVERIFY(!fallsBack(false, QStringLiteral("timeout")));
        QVERIFY(!fallsBack(true, QString()));
        QVERIFY(!fallsBack(true, QStringLiteral("failed")));
    }

    void the_note_is_quiet_when_nothing_provided_the_intent_and_says_why_otherwise() {
        QCOMPARE(fallbackNote(QStringLiteral("unavailable"), QStringLiteral("lez:local")), QString());
        QCOMPARE(fallbackNote(QStringLiteral("not_declared"), QStringLiteral("lez:local")), QString());
        const QString note = fallbackNote(QStringLiteral("failed"), QStringLiteral("lez:local"));
        QVERIFY(note.contains(QStringLiteral("lez:local")) && note.contains(QStringLiteral("failed")));
        QVERIFY(note.contains(QStringLiteral("could not offer")));
        // It travels with the list and with the pick.
        const QJsonObject asked = asking(QStringLiteral("user"), QStringLiteral("local"), QStringLiteral("zxmr"), note);
        QCOMPARE(asked.value(QStringLiteral("note")).toString(), note);
        const QJsonObject listed = choosing(QStringLiteral("user"), QStringLiteral("local"), {row(kA, true)}, false, QString(), note);
        QCOMPARE(listed.value(QStringLiteral("state")).toString(), QStringLiteral("choosing"));
        QCOMPARE(listed.value(QStringLiteral("via")).toString(), QStringLiteral("zxmr"));
        QCOMPARE(listed.value(QStringLiteral("note")).toString(), note);
        const QString ref = listed.value(QStringLiteral("accounts")).toArray().at(0).toObject().value(QStringLiteral("ref")).toString();
        QVERIFY(ref.startsWith(QStringLiteral("lez:local:")));
        const QJsonObject ok = picked(QStringLiteral("user"), QStringLiteral("local"), listed.value(QStringLiteral("accounts")).toArray(), ref, QStringLiteral("zxmr"), note);
        QCOMPARE(ok.value(QStringLiteral("state")).toString(), QStringLiteral("ok"));
        QCOMPARE(ok.value(QStringLiteral("note")).toString(), note);
        // A person's cancel is a cancelled selection with no list.
        const QJsonObject c = refused(QStringLiteral("user"), QStringLiteral("cancelled"));
        QCOMPARE(c.value(QStringLiteral("state")).toString(), QStringLiteral("cancelled"));
        QVERIFY(!c.contains(QStringLiteral("accounts")));
    }

    // ── one path for both ───────────────────────────────────────────────

    void the_fallbacks_answer_has_the_shape_of_a_wallets_receipt() {
        const QJsonObject own = answer(kNet, {row(kA, true, QStringLiteral("Main")), row(kB, true)});
        QCOMPARE(own.value(QStringLiteral("state")).toString(), QStringLiteral("done"));
        for (const QJsonValue &v : own.value(QStringLiteral("accounts")).toArray()) {
            QCOMPARE(v.toObject().keys(), (QStringList{QStringLiteral("kind"), QStringLiteral("label"), QStringLiteral("ref"), QStringLiteral("short")}));
            QCOMPARE(v.toObject().value(QStringLiteral("kind")).toString(), QStringLiteral("public"));
        }
        // It is read as a wallet's receipt is: whole, with the same refs and labels.
        const Receipt viaOwn = readReceipt(kNet, own, false, true);
        QCOMPARE(viaOwn.error, QString());
        QCOMPARE(viaOwn.accounts, own.value(QStringLiteral("accounts")).toArray());
        // And a wallet that names the same account as the fallback lists gives the same entry.
        const Receipt wallet = readReceipt(kNet, receipt({entry(refA(), QStringLiteral("public"), QStringLiteral("Main"))}), true, true);
        QCOMPARE(wallet.accounts.at(0), own.value(QStringLiteral("accounts")).toArray().at(0));
        QCOMPARE(viaOwn.accounts.at(0).toObject().value(QStringLiteral("short")).toString(), QStringLiteral("3eHkM3\u202611jV"));
    }

    void a_pick_is_the_same_whoever_offered_it() {
        const QJsonObject own = answer(kNet, {row(kA, true, QStringLiteral("Main"))});
        const QJsonObject fromOwn = picked(QStringLiteral("user"), kNet, own.value(QStringLiteral("accounts")).toArray(), refA());
        const Receipt wallet = readReceipt(kNet, receipt({entry(refA(), QStringLiteral("public"), QStringLiteral("Main"))}), true, true);
        QJsonObject fromWallet = picked(QStringLiteral("user"), kNet, wallet.accounts, refA(), QStringLiteral("wallet"), wallet.note);
        QCOMPARE(fromWallet.value(QStringLiteral("state")).toString(), QStringLiteral("ok"));
        QCOMPARE(fromWallet.value(QStringLiteral("via")).toString(), QStringLiteral("wallet"));
        QCOMPARE(fromOwn.value(QStringLiteral("via")).toString(), QStringLiteral("zxmr"));
        // Everything but `via` is equal.
        fromWallet.insert(QStringLiteral("via"), QStringLiteral("zxmr"));
        QCOMPARE(fromWallet, fromOwn);
        // The account to sign as is the hex of the base58 id; the entry is what the module stores with the choice.
        QCOMPARE(fromOwn.value(QStringLiteral("account")).toString(), kA);
        QCOMPARE(fromOwn.value(QStringLiteral("ref")).toString(), refA());
        QCOMPARE(fromOwn.value(QStringLiteral("label")).toString(), QStringLiteral("Main"));
        QCOMPARE(fromOwn.value(QStringLiteral("entry")).toObject(), entry(refA(), QStringLiteral("public"), QStringLiteral("Main")));
    }

    void a_picks_note_is_kept_and_the_hex_is_no_ref() {
        const QJsonArray offered{entry(refA(), QStringLiteral("public"), QStringLiteral("Main"))};
        QCOMPARE(picked(QStringLiteral("user"), kNet, offered, refA(), QStringLiteral("wallet"), QStringLiteral("a note")).value(QStringLiteral("note")).toString(), QStringLiteral("a note"));
        QCOMPARE(picked(QStringLiteral("user"), kNet, QJsonArray{entry(kA)}, kA).value(QStringLiteral("state")).toString(), QStringLiteral("failed"));
    }

    void the_wallet_is_needed_until_the_selection_is_over() {
        const QString role = QStringLiteral("user");
        QVERIFY(needsWallet(asking(role, kNet)));
        QVERIFY(needsWallet(choosing(role, kNet, {row(kA, true)}, false, QString())));
        QVERIFY(needsWallet(unreadAccounts(role, QStringLiteral("timeout"))));
        QVERIFY(needsWallet(retrying(unreadAccounts(role, QStringLiteral("timeout")))));
        QVERIFY(!needsWallet(cancelled(role)));
        QVERIFY(!needsWallet(refused(role, QStringLiteral("failed"))));
        QVERIFY(!needsWallet({}));
    }

    void asking_says_who_is_asked() {
        QCOMPARE(asking(QStringLiteral("user"), kNet).value(QStringLiteral("via")).toString(), QStringLiteral("wallet"));
        QCOMPARE(asking(QStringLiteral("user"), kNet, QStringLiteral("zxmr")).value(QStringLiteral("via")).toString(), QStringLiteral("zxmr"));
        QCOMPARE(choosing(QStringLiteral("user"), kNet, {row(kA, true)}, false, QString()).value(QStringLiteral("via")).toString(), QStringLiteral("zxmr"));
    }
};

QTEST_APPLESS_MAIN(SelectLogicTest)
#include "select_logic_test.moc"
