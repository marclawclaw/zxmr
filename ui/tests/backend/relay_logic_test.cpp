// What the view may call through the backend (src/relay_logic.h): the allow-list and the arguments.
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QtTest>

#include "relay_logic.h"

using namespace zxmrrelay;

namespace {
const QString kZxmr = QStringLiteral("zxmr_module");
const QString kAtt = QStringLiteral("monero_attestation_module");
const QString kNode = QStringLiteral("monero_node_module");
const QString kLez = QStringLiteral("lez_core");
const QString kTx = QStringLiteral("9990b87991e6113c7d5f866ff77dc76f1cf47be3143bbd2f5ee38e9fe280779a");
}  // namespace

class RelayLogicTest : public QObject {
    Q_OBJECT
private slots:
    // Every call ZxmrClient.qml makes goes out, with its arguments typed.
    void the_views_calls_are_allowed() {
        const QList<QPair<QString, QString>> calls{
            {kZxmr, QStringLiteral("get_config")}, {kZxmr, QStringLiteral("state")},
            {kZxmr, QStringLiteral("records")}, {kZxmr, QStringLiteral("wallet_automation")},
            {kZxmr, QStringLiteral("verification")},
            {kAtt, QStringLiteral("get_config")}, {kAtt, QStringLiteral("disputes")},
        };
        for (const auto &c : calls) {
            const Call r = read(c.first, c.second, QStringLiteral("[]"));
            QVERIFY2(r.error.isEmpty(), qPrintable(r.error));
            QVERIFY(r.method);
            QVERIFY(r.args.isEmpty());
        }
        const Call token = read(kZxmr, QStringLiteral("token"), QStringLiteral("[1, \"\"]"));
        QVERIFY2(token.error.isEmpty(), qPrintable(token.error));
        QCOMPARE(token.args.at(0).typeId(), QMetaType::ULongLong);
        QCOMPARE(token.args.at(0).toULongLong(), 1ULL);
        QCOMPARE(token.args.at(1).toString(), QString());

        // A market's collateral as this account holds it: market, index, holder.
        const Call collateral = read(kZxmr, QStringLiteral("collateral"), QStringLiteral("[2, 0, \"\"]"));
        QVERIFY2(collateral.error.isEmpty(), qPrintable(collateral.error));
        QCOMPARE(collateral.args.size(), 3);
        QCOMPARE(collateral.args.at(0).typeId(), QMetaType::ULongLong);
        QCOMPARE(collateral.args.at(0).toULongLong(), 2ULL);
        QCOMPARE(collateral.args.at(1).typeId(), QMetaType::ULongLong);
        QCOMPARE(collateral.args.at(1).toULongLong(), 0ULL);
        QCOMPARE(collateral.args.at(2).toString(), QString());

        const Call prove = read(kZxmr, QStringLiteral("prove_deposit"),
                                QStringLiteral("[4, \"%1\", \"41dMD\", \"%1\", \"\"]").arg(kTx));
        QVERIFY2(prove.error.isEmpty(), qPrintable(prove.error));
        QCOMPARE(prove.args.size(), 5);
        QCOMPARE(prove.args.at(0).toULongLong(), 4ULL);
        QCOMPARE(prove.args.at(1).toString(), kTx);

        // A background job's status: one job number, a whole number (a digit string as well).
        const Call job = read(kZxmr, QStringLiteral("job_status"), QStringLiteral("[12]"));
        QVERIFY2(job.error.isEmpty(), qPrintable(job.error));
        QCOMPARE(job.args.size(), 1);
        QCOMPARE(job.args.at(0).typeId(), QMetaType::ULongLong);
        QCOMPARE(job.args.at(0).toULongLong(), 12ULL);
        QVERIFY(read(kZxmr, QStringLiteral("job_status"), QStringLiteral("[\"12\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("job_status"), QStringLiteral("[]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("job_status"), QStringLiteral("[-1]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("job_status"), QStringLiteral("[1.5]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("job_status"), QStringLiteral("[\"twelve\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("job_status"), QStringLiteral("[1, 2]")).error.isEmpty());

        // The open wallet's accounts and a public account's balance: reads, for the account picker.
        const Call accounts = read(kLez, QStringLiteral("list_accounts"), QStringLiteral("[]"));
        QVERIFY2(accounts.error.isEmpty(), qPrintable(accounts.error));
        QVERIFY(accounts.args.isEmpty());
        const Call balance = read(kLez, QStringLiteral("get_balance"), QStringLiteral("[\"%1\", true]").arg(kTx));
        QVERIFY2(balance.error.isEmpty(), qPrintable(balance.error));
        QCOMPARE(balance.args.size(), 2);
        QCOMPARE(balance.args.at(0).toString(), kTx);
        QCOMPARE(balance.args.at(1).typeId(), QMetaType::Bool);
        QCOMPARE(balance.args.at(1).toBool(), true);
        // The flag is a JSON boolean, not a string or a number; both arguments are required.
        QVERIFY(!read(kLez, QStringLiteral("get_balance"), QStringLiteral("[\"%1\", \"true\"]").arg(kTx)).error.isEmpty());
        QVERIFY(!read(kLez, QStringLiteral("get_balance"), QStringLiteral("[\"%1\", 1]").arg(kTx)).error.isEmpty());
        QVERIFY(!read(kLez, QStringLiteral("get_balance"), QStringLiteral("[\"%1\"]").arg(kTx)).error.isEmpty());
        QVERIFY(!read(kLez, QStringLiteral("list_accounts"), QStringLiteral("[true]")).error.isEmpty());
        // The names the person gave an account in the LEZ App: a read too, with the same two arguments.
        const Call labels = read(kLez, QStringLiteral("get_all_labels_for_account"), QStringLiteral("[\"%1\", false]").arg(kTx));
        QVERIFY2(labels.error.isEmpty(), qPrintable(labels.error));
        QCOMPARE(labels.args.at(0).toString(), kTx);
        QCOMPARE(labels.args.at(1).toBool(), false);
        QVERIFY(!read(kLez, QStringLiteral("get_all_labels_for_account"), QStringLiteral("[\"%1\"]").arg(kTx)).error.isEmpty());
        // Adding one is a write the app never makes.
        QVERIFY(!read(kLez, QStringLiteral("add_label"), QStringLiteral("[\"x\", \"%1\", false]").arg(kTx)).error.isEmpty());

        // The attestation an OpenMarket names: program, image id, exposure cap ("" for none).
        const Call choice = read(kZxmr, QStringLiteral("attestation_choice"),
                                 QStringLiteral("[\"%1\", \"%1\", \"1000000000000\"]").arg(kTx));
        QVERIFY2(choice.error.isEmpty(), qPrintable(choice.error));
        QCOMPARE(choice.args.size(), 3);
        QCOMPARE(choice.args.at(2).toString(), QStringLiteral("1000000000000"));
        QVERIFY(!read(kZxmr, QStringLiteral("attestation_choice"), QStringLiteral("[\"%1\", \"%1\"]").arg(kTx)).error.isEmpty());
        // The reserve message of a market, to show before a vault is opened.
        const Call message = read(kZxmr, QStringLiteral("reserve_message"), QStringLiteral("[3]"));
        QVERIFY2(message.error.isEmpty(), qPrintable(message.error));
        QCOMPARE(message.args.at(0).toULongLong(), 3ULL);
        QVERIFY(!read(kZxmr, QStringLiteral("reserve_message"), QStringLiteral("[\"3\\u0000\"]")).error.isEmpty());

        for (const QString &m : {QStringLiteral("configure"), QStringLiteral("submit")})
            QVERIFY(read(kZxmr, m, QStringLiteral("[\"{}\"]")).error.isEmpty());
        for (const QString &m : {QStringLiteral("attestation"), QStringLiteral("suspicious_headers"), QStringLiteral("configure")})
            QVERIFY(read(kAtt, m, QStringLiteral("[\"\"]")).error.isEmpty());
        QVERIFY(read(kAtt, QStringLiteral("challenge"), QStringLiteral("[\"\", \"{}\"]")).error.isEmpty());
        // The Deploy page: status, a program from a file, starting the bridge and the attestation, a market's token.
        const Call status = read(kZxmr, QStringLiteral("deploy_status"), QStringLiteral("[]"));
        QVERIFY2(status.error.isEmpty(), qPrintable(status.error));
        const Call deploy = read(kZxmr, QStringLiteral("deploy"), QStringLiteral("[\"ata\", \"/guests/ata.bin\"]"));
        QVERIFY2(deploy.error.isEmpty(), qPrintable(deploy.error));
        QCOMPARE(deploy.args.at(1).toString(), QStringLiteral("/guests/ata.bin"));
        QVERIFY(!read(kZxmr, QStringLiteral("deploy"), QStringLiteral("[\"ata\"]")).error.isEmpty());
        QVERIFY(read(kZxmr, QStringLiteral("initialize"), QStringLiteral("[\"\", \"\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("initialize"), QStringLiteral("[]")).error.isEmpty());
        const Call createToken = read(kZxmr, QStringLiteral("create_token"), QStringLiteral("[3]"));
        QVERIFY2(createToken.error.isEmpty(), qPrintable(createToken.error));
        QCOMPARE(createToken.args.at(0).typeId(), QMetaType::ULongLong);
        QVERIFY(!read(kZxmr, QStringLiteral("create_token"), QStringLiteral("[\"three\"]")).error.isEmpty());
        QVERIFY(read(kAtt, QStringLiteral("initialize"), QStringLiteral("[\"\", \"unchecked\"]")).error.isEmpty());
        QVERIFY(!read(kAtt, QStringLiteral("initialize"), QStringLiteral("[\"\"]")).error.isEmpty());
        QVERIFY(read(kNode, QStringLiteral("get_node_config"), QStringLiteral("[\"regtest\"]")).error.isEmpty());
        QVERIFY(read(kNode, QStringLiteral("get_info"), QStringLiteral("[\"regtest\"]")).error.isEmpty());
        const Call place = read(kAtt, QStringLiteral("place"), QStringLiteral("[\"\", \"%1\"]").arg(kTx));
        QVERIFY2(place.error.isEmpty(), qPrintable(place.error));
        QCOMPARE(place.args.at(1).toString(), kTx);
        // What the attestation holds at the last heights; pushing headers by hand.
        const Call hs = read(kAtt, QStringLiteral("headers"), QStringLiteral("[\"\", 3412081, 3412090]"));
        QVERIFY2(hs.error.isEmpty(), qPrintable(hs.error));
        QCOMPARE(hs.args.at(2).toULongLong(), 3412090ULL);
        const Call push = read(kAtt, QStringLiteral("push_headers"), QStringLiteral("[3412090]"));
        QVERIFY2(push.error.isEmpty(), qPrintable(push.error));
        QCOMPARE(push.args.at(0).toULongLong(), 3412090ULL);
        QVERIFY(!read(kAtt, QStringLiteral("push_headers"), QStringLiteral("[-1]")).error.isEmpty());
        // The push is a job (v0.3.8): its progress is read, and it can be stopped; neither takes an argument.
        QVERIFY(read(kAtt, QStringLiteral("push_status"), QStringLiteral("[]")).error.isEmpty());
        QVERIFY(read(kAtt, QStringLiteral("push_cancel"), QStringLiteral("[]")).error.isEmpty());
        QVERIFY(!read(kAtt, QStringLiteral("push_status"), QStringLiteral("[1]")).error.isEmpty());
        QVERIFY(read(kAtt, QStringLiteral("relayer"), QStringLiteral("[\"\", \"\"]")).error.isEmpty());
        QVERIFY(read(kAtt, QStringLiteral("stake"), QStringLiteral("[]")).error.isEmpty());
        // The Stakes page: leaving, then withdrawing; neither takes an argument.
        QVERIFY(read(kAtt, QStringLiteral("unstake"), QStringLiteral("[]")).error.isEmpty());
        QVERIFY(read(kAtt, QStringLiteral("withdraw"), QStringLiteral("[]")).error.isEmpty());
        QVERIFY(!read(kAtt, QStringLiteral("withdraw"), QStringLiteral("[\"x\"]")).error.isEmpty());
        // No transaction for a dispute without the person's agreement: what awaits an answer (a read),
        // one move (a claim, with its challenger when the claim has several) and the choice to answer
        // on its own (a boolean).
        QVERIFY(read(kAtt, QStringLiteral("awaiting"), QStringLiteral("[]")).error.isEmpty());
        QVERIFY(!read(kAtt, QStringLiteral("awaiting"), QStringLiteral("[\"\"]")).error.isEmpty());
        const Call respond = read(kAtt, QStringLiteral("respond"), QStringLiteral("[\"\", \"%1\", \"%1\"]").arg(kTx));
        QVERIFY2(respond.error.isEmpty(), qPrintable(respond.error));
        QCOMPARE(respond.args.size(), 3);
        QCOMPARE(respond.args.at(1).toString(), kTx);
        QVERIFY(read(kAtt, QStringLiteral("respond"), QStringLiteral("[\"%1\", \"%1\", \"\"]").arg(kTx)).error.isEmpty());
        for (const QString &args : {QStringLiteral("[\"\", \"\", \"\"]"), QStringLiteral("[\"\", \"{}\", \"\"]"),
                                    QStringLiteral("[\"nope\", \"%1\", \"\"]").arg(kTx), QStringLiteral("[\"\", \"%1\", \"nope\"]").arg(kTx),
                                    QStringLiteral("[\"\", \"%1\"]").arg(kTx)})
            QVERIFY2(!read(kAtt, QStringLiteral("respond"), args).error.isEmpty(), qPrintable(args));
        const Call auto_ = read(kAtt, QStringLiteral("set_auto_defend"), QStringLiteral("[true]"));
        QVERIFY2(auto_.error.isEmpty(), qPrintable(auto_.error));
        QCOMPARE(auto_.args.at(0).typeId(), QMetaType::Bool);
        QCOMPARE(auto_.args.at(0).toBool(), true);
        QVERIFY(!read(kAtt, QStringLiteral("set_auto_defend"), QStringLiteral("[\"true\"]")).error.isEmpty());
        QVERIFY(!read(kAtt, QStringLiteral("set_auto_defend"), QStringLiteral("[1]")).error.isEmpty());
        QVERIFY(!read(kAtt, QStringLiteral("set_auto_defend"), QStringLiteral("[]")).error.isEmpty());
        // Not the bridge module's.
        QVERIFY(!read(kZxmr, QStringLiteral("respond"), QStringLiteral("[\"\", \"%1\", \"\"]").arg(kTx)).error.isEmpty());
        const Call range = read(kNode, QStringLiteral("raw_json_rpc"),
                                QStringLiteral("[\"regtest\", \"get_block_headers_range\", "
                                               "\"{\\\"start_height\\\":3412081,\\\"end_height\\\":3412090}\"]"));
        QVERIFY2(range.error.isEmpty(), qPrintable(range.error));
        QCOMPARE(range.args.size(), 3);
        QCOMPARE(range.args.at(1).toString(), QStringLiteral("get_block_headers_range"));
        QVERIFY(read(kNode, QStringLiteral("set_node_config"),
                     QStringLiteral("[\"regtest\", \"{\\\"url\\\":\\\"http://127.0.0.1:18081\\\"}\"]")).error.isEmpty());
    }

    // Relay · Headers' logic: three calls, each given JSON of the shape it names.
    void the_headers_logic_is_allowed() {
        for (const char *name : {"headers_view", "headers_push_text", "headers_answers"}) {
            const Call ok = read(kZxmr, QString::fromLatin1(name), QStringLiteral("[\"{\\\"follow\\\":\\\"lez\\\"}\"]"));
            QVERIFY2(ok.error.isEmpty(), qPrintable(ok.error));
            QCOMPARE(ok.args.size(), 1);
            QVERIFY(!read(kZxmr, QString::fromLatin1(name), QStringLiteral("[\"[1]\"]")).error.isEmpty());
            QVERIFY(!read(kZxmr, QString::fromLatin1(name), QStringLiteral("[\"nope\"]")).error.isEmpty());
            QVERIFY(!read(kZxmr, QString::fromLatin1(name), QStringLiteral("[]")).error.isEmpty());
        }
        const Call times = read(kZxmr, QStringLiteral("headers_times"), QStringLiteral("[1700000000000, \"[{\\\"at\\\":1,\\\"tense\\\":\\\"past\\\"}]\"]"));
        QVERIFY2(times.error.isEmpty(), qPrintable(times.error));
        QCOMPARE(times.args.size(), 2);
        QVERIFY(!read(kZxmr, QStringLiteral("headers_times"), QStringLiteral("[1, \"{}\"]")).error.isEmpty());
        // Not the attestation module's, and no others of the name.
        QVERIFY(!read(kAtt, QStringLiteral("headers_view"), QStringLiteral("[\"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("headers_send"), QStringLiteral("[\"{}\"]")).error.isEmpty());
    }

    // Try the protocol: a read and one push, neither with an argument (the module reads what it needs).
    void the_false_header_calls_take_nothing() {
        for (const char *name : {"forge_status", "forge_header"}) {
            const Call ok = read(kZxmr, QString::fromLatin1(name), QStringLiteral("[]"));
            QVERIFY2(ok.error.isEmpty(), qPrintable(ok.error));
            QCOMPARE(ok.args.size(), 0);
            // No arguments to smuggle a network or an account through.
            QVERIFY(!read(kZxmr, QString::fromLatin1(name), QStringLiteral("[\"regtest\"]")).error.isEmpty());
            // Not the attestation module's.
            QVERIFY(!read(kAtt, QString::fromLatin1(name), QStringLiteral("[]")).error.isEmpty());
        }
    }

    // What a confirmation says about fees, and the headers a person finalizes.
    void the_spending_calls_are_allowed() {
        const Call fees = read(kZxmr, QStringLiteral("spend_estimate"),
                               QStringLiteral("[\"{\\\"items\\\":[{\\\"spend\\\":\\\"stake\\\"}]}\"]"));
        QVERIFY2(fees.error.isEmpty(), qPrintable(fees.error));
        QCOMPARE(fees.args.size(), 1);
        QVERIFY(read(kZxmr, QStringLiteral("deploy_plan"), QStringLiteral("[\"/tmp/zxmr.bin\"]")).error.isEmpty());
        for (const char *name : {"finalize_ready", "finalize_headers"}) {
            QVERIFY(read(kZxmr, QString::fromLatin1(name), QStringLiteral("[]")).error.isEmpty());
            // No argument to name another's headers with.
            QVERIFY(!read(kZxmr, QString::fromLatin1(name), QStringLiteral("[120]")).error.isEmpty());
            QVERIFY(!read(kAtt, QString::fromLatin1(name), QStringLiteral("[]")).error.isEmpty());
        }
    }

    // The price feeds' group: their status, what a token or a feed is, creating a feed, posting a
    // price, keeping a feed fresh or not.
    void the_oracles_calls_are_allowed() {
        const QString feed = QString(64, QLatin1Char('f'));
        const QString token = QString(64, QLatin1Char('a'));
        const Call status = read(kZxmr, QStringLiteral("oracle_status"), QStringLiteral("[]"));
        QVERIFY2(status.error.isEmpty(), qPrintable(status.error));
        // oracle_post is gone with set_price: a price is posted to a feed account.
        QVERIFY(!read(kZxmr, QStringLiteral("oracle_post"), QStringLiteral("[1, 0, \"165800000\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("set_price"), QStringLiteral("[1, 0, \"165800000\"]")).error.isEmpty());
        const Call post = read(kZxmr, QStringLiteral("feed_post"), QStringLiteral("[\"%1\", \"165800000\"]").arg(feed));
        QVERIFY2(post.error.isEmpty(), qPrintable(post.error));
        QCOMPARE(post.args.size(), 2);
        QCOMPARE(post.args.at(0).toString(), feed);
        QCOMPARE(post.args.at(1).toString(), QStringLiteral("165800000"));
        // A u128's worth of digits.
        QVERIFY(read(kZxmr, QStringLiteral("feed_post"), QStringLiteral("[\"%1\", \"340282366920938463463374607431768211455\"]").arg(feed)).error.isEmpty());
        // Keep fresh: at a price, or at the one configured (empty).
        QVERIFY(read(kZxmr, QStringLiteral("oracle_keep_fresh"), QStringLiteral("[\"%1\", \"412000000000\"]").arg(feed)).error.isEmpty());
        QVERIFY(read(kZxmr, QStringLiteral("oracle_keep_fresh"), QStringLiteral("[\"%1\", \"\"]").arg(feed)).error.isEmpty());
        const Call stop = read(kZxmr, QStringLiteral("oracle_stop_keeping"), QStringLiteral("[\"%1\"]").arg(feed));
        QVERIFY2(stop.error.isEmpty(), qPrintable(stop.error));
        QCOMPARE(stop.args.size(), 1);
        // Creating a feed: native, or a token definition.
        QVERIFY(read(kZxmr, QStringLiteral("feed_create"), QStringLiteral("[\"native\"]")).error.isEmpty());
        QVERIFY(read(kZxmr, QStringLiteral("feed_create"), QStringLiteral("[\"%1\"]").arg(token)).error.isEmpty());
        // Reads: what a token is, whether a feed prices it.
        QVERIFY(read(kZxmr, QStringLiteral("token_info"), QStringLiteral("[\"native\"]")).error.isEmpty());
        const Call info = read(kZxmr, QStringLiteral("token_info"), QStringLiteral("[\"%1\"]").arg(token));
        QVERIFY2(info.error.isEmpty(), qPrintable(info.error));
        QCOMPARE(info.args.at(0).toString(), token);
        const Call check = read(kZxmr, QStringLiteral("feed_check"), QStringLiteral("[\"%1\", \"native\"]").arg(feed));
        QVERIFY2(check.error.isEmpty(), qPrintable(check.error));
        QCOMPARE(check.args.size(), 2);
        // Every feed or oracle call is on the list once, and none of them is a password-taking duty.
        int n = 0;
        for (const Method &m : allowed())
            if (m.method.startsWith(QStringLiteral("oracle_")) || m.method.startsWith(QStringLiteral("feed_"))
                || m.method == QStringLiteral("token_info")) {
                QCOMPARE(m.module, kZxmr);
                ++n;
            }
        QCOMPARE(n, 7);
    }

    // The curator's logic: reads that build and check what a curator may send, and send nothing.
    void the_curators_logic_is_allowed() {
        const Call meta = read(kZxmr, QStringLiteral("curate_meta"), QStringLiteral("[]"));
        QVERIFY2(meta.error.isEmpty(), qPrintable(meta.error));
        const Call view = read(kZxmr, QStringLiteral("curate_view"), QStringLiteral("[1, \"{\\\"now\\\":5}\"]"));
        QVERIFY2(view.error.isEmpty(), qPrintable(view.error));
        QCOMPARE(view.args.at(0).typeId(), QMetaType::ULongLong);
        QVERIFY(read(kZxmr, QStringLiteral("curate_view"), QStringLiteral("[1, \"\"]")).error.isEmpty());
        const Call plan = read(kZxmr, QStringLiteral("curate_plan"),
                               QStringLiteral("[\"param\", 1, \"{\\\"key\\\":\\\"curator_fee_bps\\\",\\\"text\\\":\\\"0.2\\\"}\", \"{}\"]"));
        QVERIFY2(plan.error.isEmpty(), qPrintable(plan.error));
        QCOMPARE(plan.args.size(), 4);
        QCOMPARE(plan.args.at(0).toString(), QStringLiteral("param"));
        const Call wizard = read(kZxmr, QStringLiteral("curate_wizard"), QStringLiteral("[\"{\\\"draft\\\":{}}\", \"{}\"]"));
        QVERIFY2(wizard.error.isEmpty(), qPrintable(wizard.error));
        // The text of an id (address_of) is a pure read of a text; the context goes with it, unread.
        const Call address = read(kZxmr, QStringLiteral("address_of"), QStringLiteral("[\"11111111111111111111111111111111\", \"{}\"]"));
        QVERIFY2(address.error.isEmpty(), qPrintable(address.error));
        QCOMPARE(address.args.size(), 2);
        QVERIFY(!read(kZxmr, QStringLiteral("address_of"), QStringLiteral("[\"1\"]")).error.isEmpty());
        QVERIFY(!read(kAtt, QStringLiteral("address_of"), QStringLiteral("[\"1\", \"{}\"]")).error.isEmpty());
        // Every curate call is the module's, and none of them sends.
        int n = 0;
        for (const Method &m : allowed())
            if (m.method.startsWith(QStringLiteral("curate_"))) {
                QCOMPARE(m.module, kZxmr);
                ++n;
            }
        QCOMPARE(n, 4);
    }

    // The accounts of the roles: what each acts as, what a change would do, and the change.
    void the_accounts_of_the_roles_are_allowed() {
        const QString account = QStringLiteral("ab").repeated(32);
        QVERIFY(read(kZxmr, QStringLiteral("role_accounts"), QStringLiteral("[]")).error.isEmpty());
        const Call c = read(kZxmr, QStringLiteral("account_change"), QStringLiteral("[\"curator\", \"%1\"]").arg(account));
        QVERIFY2(c.error.isEmpty(), qPrintable(c.error));
        QCOMPARE(c.args.size(), 2);
        // choose_account takes what the person was shown of what the change leaves behind (the warnings, as
        // text), never a flag: zxmr_module refuses when it is no longer what the change leaves behind.
        const Call chosen = read(kZxmr, QStringLiteral("choose_account"), QStringLiteral("[\"curator\", \"%1\", \"[]\"]").arg(account));
        QVERIFY2(chosen.error.isEmpty(), qPrintable(chosen.error));
        QCOMPARE(chosen.args.size(), 3);
        QVERIFY(!read(kZxmr, QStringLiteral("choose_account"), QStringLiteral("[\"curator\", \"%1\"]").arg(account)).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("choose_account"), QStringLiteral("[\"curator\", \"%1\", true]").arg(account)).error.isEmpty());
        for (const QString &m : {QStringLiteral("account_change"), QStringLiteral("choose_account")}) {
            QVERIFY(!read(kZxmr, m, QStringLiteral("[\"curator\"]")).error.isEmpty());
            QVERIFY(!read(kAtt, m, QStringLiteral("[\"curator\", \"%1\", \"[]\"]").arg(account)).error.isEmpty());
        }
        QVERIFY(!read(kZxmr, QStringLiteral("role_accounts"), QStringLiteral("[1]")).error.isEmpty());
    }

    // The operator's logic: one read, the request and the context JSON objects, and it sends nothing.
    void the_operators_logic_is_allowed() {
        const Call view = read(kZxmr, QStringLiteral("operate_view"),
                               QStringLiteral("[\"{\\\"market\\\":1}\", \"{\\\"now\\\":5}\"]"));
        QVERIFY2(view.error.isEmpty(), qPrintable(view.error));
        QCOMPARE(view.args.size(), 2);
        QVERIFY(read(kZxmr, QStringLiteral("operate_view"), QStringLiteral("[\"\", \"\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("operate_view"), QStringLiteral("[\"[1]\", \"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("operate_view"), QStringLiteral("[\"{}\", \"nope\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("operate_view"), QStringLiteral("[\"{}\"]")).error.isEmpty());
        QVERIFY(!read(kAtt, QStringLiteral("operate_view"), QStringLiteral("[\"{}\", \"{}\"]")).error.isEmpty());
        // The holder's side is the same kind of read.
        QVERIFY(read(kZxmr, QStringLiteral("send_plan"), QStringLiteral("[\"{}\", \"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("send_plan"), QStringLiteral("[\"[1]\", \"{}\"]")).error.isEmpty());
        QVERIFY(read(kZxmr, QStringLiteral("send_zxmr"), QStringLiteral("[\"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("send_zxmr"), QStringLiteral("[\"nope\"]")).error.isEmpty());
        QVERIFY(read(kZxmr, QStringLiteral("sends"), QStringLiteral("[]")).error.isEmpty());
        QVERIFY(read(kZxmr, QStringLiteral("use_view"), QStringLiteral("[\"{}\", \"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("use_view"), QStringLiteral("[\"[1]\", \"{}\"]")).error.isEmpty());
        // The overview takes the context alone.
        QVERIFY(read(kZxmr, QStringLiteral("overview"), QStringLiteral("[\"{\\\"now\\\":5}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("overview"), QStringLiteral("[\"[1]\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("overview"), QStringLiteral("[\"{}\", \"{}\"]")).error.isEmpty());
        // The minimum is an action a curator may plan.
        const Call plan = read(kZxmr, QStringLiteral("curate_plan"),
                               QStringLiteral("[\"minimum\", 1, \"{\\\"index\\\":0,\\\"amount\\\":\\\"500\\\"}\", \"{}\"]"));
        QVERIFY2(plan.error.isEmpty(), qPrintable(plan.error));
    }

    // A plan is of an action the module knows; its arguments and context are JSON objects.
    void the_curators_arguments_are_checked() {
        QVERIFY(!read(kZxmr, QStringLiteral("curate_plan"), QStringLiteral("[\"submit\", 1, \"{}\", \"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("curate_plan"), QStringLiteral("[\"param\", 1, \"[1]\", \"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("curate_plan"), QStringLiteral("[\"param\", 1, \"{}\", \"nope\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("curate_plan"), QStringLiteral("[\"param\", \"x\", \"{}\", \"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("curate_plan"), QStringLiteral("[\"param\", 1, \"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("curate_view"), QStringLiteral("[1, \"[]\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("curate_wizard"), QStringLiteral("[\"\", \"{}\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("curate_wizard"), QStringLiteral("[\"{}\", \"1\"]")).error.isEmpty());
        // Not the attestation module's.
        QVERIFY(!read(kAtt, QStringLiteral("curate_meta"), QStringLiteral("[]")).error.isEmpty());
    }

    // A price is digits, more than zero, as many as a u128 has; a post needs one. A feed is an
    // account (64 hex digits), a token is `native` or one.
    void the_oracles_arguments_are_checked() {
        const QString feed = QString(64, QLatin1Char('f'));
        const QStringList bad{QStringLiteral("0"), QStringLiteral("000"), QStringLiteral("-5"), QStringLiteral("1.5"),
                              QStringLiteral("1e6"), QStringLiteral("0x10"), QStringLiteral(" 5"), QStringLiteral("1,000"),
                              QStringLiteral("1234567890123456789012345678901234567890"), QStringLiteral("abc")};
        for (const QString &p : bad) {
            const QString args = QStringLiteral("[\"%1\", \"%2\"]").arg(feed, p);
            const Call post = read(kZxmr, QStringLiteral("feed_post"), args);
            QVERIFY2(!post.error.isEmpty(), qPrintable(p));
            QVERIFY(post.args.isEmpty());
            QVERIFY2(!read(kZxmr, QStringLiteral("oracle_keep_fresh"), args).error.isEmpty(), qPrintable(p));
        }
        // A post has no "keep the configured one".
        QVERIFY(!read(kZxmr, QStringLiteral("feed_post"), QStringLiteral("[\"%1\", \"\"]").arg(feed)).error.isEmpty());
        // A feed is 64 hex digits: not a market's number, not short, not hex-looking text.
        for (const QString &f : {QStringLiteral("1"), QStringLiteral("abc"), QString(63, QLatin1Char('f')), QString(65, QLatin1Char('f')),
                                 QString(64, QLatin1Char('g')), QStringLiteral("native"), QString()}) {
            QVERIFY2(!read(kZxmr, QStringLiteral("feed_post"), QStringLiteral("[\"%1\", \"5\"]").arg(f)).error.isEmpty(), qPrintable(f));
            QVERIFY2(!read(kZxmr, QStringLiteral("oracle_keep_fresh"), QStringLiteral("[\"%1\", \"5\"]").arg(f)).error.isEmpty(), qPrintable(f));
            QVERIFY2(!read(kZxmr, QStringLiteral("oracle_stop_keeping"), QStringLiteral("[\"%1\"]").arg(f)).error.isEmpty(), qPrintable(f));
            QVERIFY2(!read(kZxmr, QStringLiteral("feed_check"), QStringLiteral("[\"%1\", \"native\"]").arg(f)).error.isEmpty(), qPrintable(f));
        }
        // A token is `native` or 64 hex digits: no symbol, no empty (nobody types 64 zeros for native).
        for (const QString &t : {QStringLiteral("LGO"), QStringLiteral("lgo"), QString(), QStringLiteral("Native"), QString(63, QLatin1Char('a')),
                                 QString(64, QLatin1Char('z'))}) {
            QVERIFY2(!read(kZxmr, QStringLiteral("feed_create"), QStringLiteral("[\"%1\"]").arg(t)).error.isEmpty(), qPrintable(t));
            QVERIFY2(!read(kZxmr, QStringLiteral("token_info"), QStringLiteral("[\"%1\"]").arg(t)).error.isEmpty(), qPrintable(t));
            QVERIFY2(!read(kZxmr, QStringLiteral("feed_check"), QStringLiteral("[\"%1\", \"%2\"]").arg(feed, t)).error.isEmpty(), qPrintable(t));
        }
        // Types and counts, as any call's.
        QVERIFY(!read(kZxmr, QStringLiteral("feed_post"), QStringLiteral("[\"%1\", 5]").arg(feed)).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("feed_post"), QStringLiteral("[1, 0, \"5\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("feed_post"), QStringLiteral("[\"%1\"]").arg(feed)).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("oracle_stop_keeping"), QStringLiteral("[1, 0]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("oracle_status"), QStringLiteral("[1]")).error.isEmpty());
        // Nothing else of the oracle's goes out.
        for (const QString &m : {QStringLiteral("oracle_set_config"), QStringLiteral("oracle_refresh"), QStringLiteral("oracle"),
                                 QStringLiteral("oracle_post"), QStringLiteral("set_price")})
            QVERIFY(!read(kZxmr, m, QStringLiteral("[]")).error.isEmpty());
        QVERIFY(!read(kAtt, QStringLiteral("oracle_status"), QStringLiteral("[]")).error.isEmpty());
        // The Deploy page's group takes the price-feed program as the others (a name and a path).
        QVERIFY(read(kZxmr, QStringLiteral("deploy"), QStringLiteral("[\"feed\", \"/guests/feed.bin\"]")).error.isEmpty());
    }

    // Anything else is refused, and nothing goes out.
    void unknown_calls_are_refused() {
        const QList<QPair<QString, QString>> calls{
            {kZxmr, QStringLiteral("register_vault")},          // a password-taking duty
            {kZxmr, QStringLiteral("get")},                     // real, but not one the view makes
            {kAtt, QStringLiteral("relay")},
            {kAtt, QStringLiteral("set_acts_for")},             // not offered yet
            {kNode, QStringLiteral("generateblocks")},
            {QStringLiteral("lez_core"), QStringLiteral("open")},
            // lez_core is read only here: it never creates accounts, signs or sends.
            {kLez, QStringLiteral("create_account_public")},
            {kLez, QStringLiteral("send_generic_public_transaction")},
            {kLez, QStringLiteral("get_public_account_initial_key")},
            {kLez, QStringLiteral("bridge_withdraw")},
            {QStringLiteral("phi_monero_wallet_core_module"), QStringLiteral("get_config")},
            {QStringLiteral("phi_monero_wallet_backend"), QStringLiteral("confirm_send")},
            {QStringLiteral("capability_module"), QStringLiteral("registerRestriction")},
            {QString(), QString()},
            {QStringLiteral("zxmr_module.get_config"), QString()},
        };
        for (const auto &c : calls) {
            const Call r = read(c.first, c.second, QStringLiteral("[]"));
            QVERIFY2(!r.error.isEmpty(), qPrintable(c.first + QLatin1Char('.') + c.second));
            QVERIFY(r.method == nullptr);
            QVERIFY(r.args.isEmpty());
            QVERIFY(r.error.contains(QStringLiteral("not a call")));
        }
        // Case matters: the pair is matched exactly.
        QVERIFY(!read(QStringLiteral("ZXMR_MODULE"), QStringLiteral("state"), {}).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("State"), {}).error.isEmpty());
    }

    void arguments_are_checked() {
        // Count.
        QVERIFY(!read(kZxmr, QStringLiteral("state"), QStringLiteral("[1]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("token"), QStringLiteral("[1]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("token"), QStringLiteral("[1, \"\", 2]")).error.isEmpty());
        // Types.
        QVERIFY(!read(kZxmr, QStringLiteral("token"), QStringLiteral("[\"x\", \"\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("token"), QStringLiteral("[-1, \"\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("token"), QStringLiteral("[1.5, \"\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("token"), QStringLiteral("[1, 2]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("token"), QStringLiteral("[1, null]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("configure"), QStringLiteral("[{}]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("collateral"), QStringLiteral("[2, \"\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("collateral"), QStringLiteral("[2, \"0\", 3]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("collateral"), QStringLiteral("[2, -1, \"\"]")).error.isEmpty());
        // Not an array.
        QVERIFY(!read(kZxmr, QStringLiteral("state"), QStringLiteral("{}")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("state"), QStringLiteral("nope")).error.isEmpty());
        // No arguments at all reads as [].
        QVERIFY(read(kZxmr, QStringLiteral("state"), QString()).error.isEmpty());
        // A u64 past 2^53, as a decimal string.
        const Call big = read(kZxmr, QStringLiteral("token"), QStringLiteral("[\"18446744073709551615\", \"\"]"));
        QVERIFY2(big.error.isEmpty(), qPrintable(big.error));
        QCOMPARE(big.args.at(0).toULongLong(), 18446744073709551615ULL);
        QVERIFY(!read(kZxmr, QStringLiteral("token"), QStringLiteral("[\"18446744073709551616\", \"\"]")).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("token"), QStringLiteral("[\"1e3\", \"\"]")).error.isEmpty());
    }

    // monero_node_module's escape hatch reads the last headers, and nothing else: no other
    // method (a send, a mining call), no other parameter, at most kMaxHeaderRange headers.
    void raw_json_rpc_reads_headers_only() {
        auto rpc = [](const QString &method, const QString &params) {
            const QJsonArray a{QStringLiteral("regtest"), method, params};
            return read(kNode, QStringLiteral("raw_json_rpc"), QString::fromUtf8(QJsonDocument(a).toJson()));
        };
        const QString ok = QStringLiteral("{\"start_height\":100,\"end_height\":109}");
        QVERIFY(rpc(QStringLiteral("get_block_headers_range"), ok).error.isEmpty());
        QVERIFY(rpc(QStringLiteral("get_block_headers_range"), QStringLiteral("{\"start_height\":100,\"end_height\":100}")).error.isEmpty());
        const QList<QPair<QString, QString>> refused{
            {QStringLiteral("generateblocks"), ok},
            {QStringLiteral("submit_block"), QStringLiteral("[\"00\"]")},
            {QStringLiteral("relay_tx"), ok},
            {QStringLiteral("get_block_headers_range "), ok},
            {QStringLiteral("get_block_headers_range"), QStringLiteral("[100, 109]")},
            {QStringLiteral("get_block_headers_range"), QStringLiteral("{\"start_height\":100}")},
            {QStringLiteral("get_block_headers_range"), QStringLiteral("{\"start_height\":100,\"end_height\":109,\"fill_pow_hash\":true}")},
            {QStringLiteral("get_block_headers_range"), QStringLiteral("{\"start_height\":\"100\",\"end_height\":109}")},
            {QStringLiteral("get_block_headers_range"), QStringLiteral("{\"start_height\":-1,\"end_height\":9}")},
            {QStringLiteral("get_block_headers_range"), QStringLiteral("{\"start_height\":109,\"end_height\":100}")},
            {QStringLiteral("get_block_headers_range"), QStringLiteral("{\"start_height\":100,\"end_height\":120}")},
            {QStringLiteral("get_block_headers_range"), QStringLiteral("nope")},
        };
        for (const auto &r : refused) {
            const Call c = rpc(r.first, r.second);
            QVERIFY2(!c.error.isEmpty(), qPrintable(r.first + QLatin1Char(' ') + r.second));
            QVERIFY(c.args.isEmpty());
        }
        // Its other arguments are typed as any call's.
        QVERIFY(!read(kNode, QStringLiteral("raw_json_rpc"), QStringLiteral("[\"regtest\", \"get_block_headers_range\"]")).error.isEmpty());
        QVERIFY(!read(kNode, QStringLiteral("raw_json_rpc"), QStringLiteral("[\"regtest\", \"get_block_headers_range\", {}]")).error.isEmpty());
    }

    // No wallet password crosses zXMR's view.
    void prove_deposit_takes_no_password() {
        const Call r = read(kZxmr, QStringLiteral("prove_deposit"),
                            QStringLiteral("[4, \"%1\", \"41dMD\", \"\", \"pw\"]").arg(kTx));
        QVERIFY(!r.error.isEmpty());
        QVERIFY(r.error.contains(QStringLiteral("password")));
        QVERIFY(r.args.isEmpty());
    }

    // A key image is registered with no password: the reserve wallet signs through its grant.
    void register_deposit_key_image_takes_no_password() {
        const Call ok = read(kZxmr, QStringLiteral("register_deposit_key_image"), QStringLiteral("[17, \"\"]"));
        QVERIFY2(ok.error.isEmpty(), qPrintable(ok.error));
        QCOMPARE(ok.args.at(0).toULongLong(), 17ULL);
        const Call pw = read(kZxmr, QStringLiteral("register_deposit_key_image"), QStringLiteral("[17, \"pw\"]"));
        QVERIFY(pw.error.contains(QStringLiteral("password")));
        QVERIFY(pw.args.isEmpty());
    }

    // A payment is proven with no key and no password from the view: the reserve wallet's grant gives both.
    void justify_spend_takes_no_secret() {
        const QString args = QStringLiteral("[2, \"%1\", \"[{\\\"redemption\\\":5}]\", \"%2\", \"%3\"]");
        const Call ok = read(kZxmr, QStringLiteral("justify_spend"), args.arg(kTx, QString(), QString()));
        QVERIFY2(ok.error.isEmpty(), qPrintable(ok.error));
        QCOMPARE(ok.args.at(2).toString(), QStringLiteral("[{\"redemption\":5}]"));
        QVERIFY(!read(kZxmr, QStringLiteral("justify_spend"), args.arg(kTx, kTx, QString())).error.isEmpty());
        QVERIFY(!read(kZxmr, QStringLiteral("justify_spend"), args.arg(kTx, QString(), QStringLiteral("pw"))).error.isEmpty());
    }

    // register_vault is the backend's own (openVault, after its checks of the wallet): the view
    // cannot relay it, with a password or without.
    void register_vault_is_not_relayed() {
        const Call r = read(kZxmr, QStringLiteral("register_vault"),
                            QStringLiteral("[1, 0, \"41dMD\", \"1000\", \"{}\", \"\"]"));
        QVERIFY(!r.error.isEmpty());
        QVERIFY(!r.method);
        QVERIFY(r.args.isEmpty());
    }

    void a_refusal_is_what_the_view_unwraps() {
        const QJsonObject o = QJsonDocument::fromJson(refusal(QStringLiteral("no \"such\" call")).toUtf8()).object();
        QCOMPARE(o.value(QStringLiteral("ok")).toBool(true), false);
        QCOMPARE(o.value(QStringLiteral("error")).toString(), QStringLiteral("no \"such\" call"));
    }
};

QTEST_GUILESS_MAIN(RelayLogicTest)
#include "relay_logic_test.moc"
