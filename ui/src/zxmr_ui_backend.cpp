#include "zxmr_ui_backend.h"

#include "grant_logic.h"
#include "job_logic.h"
#include "logos_sdk.h"
#include "open_logic.h"
#include "pay_logic.h"
#include "relay_logic.h"
#include "select_logic.h"
#include "setup_logic.h"
#include "time_logic.h"
#include "vault_logic.h"

#include <memory>

#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QSaveFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QTimer>

namespace {

const QString kIntents = QStringLiteral("intents_module");
const QString kZxmrModule = QStringLiteral("zxmr_module");
const QString kUnlock = QStringLiteral("monero.wallet.unlock");
const QString kManage = QStringLiteral("monero.accounts.manage");
const QString kReview = QStringLiteral("monero.wallet.review_send");
const QString kTxKey = QStringLiteral("monero.wallet.tx_key");
const QString kReceive = QStringLiteral("monero.wallet.receive_address");
const QString kAutomate = QStringLiteral("monero.wallet.automate");

// intents_module answers request/result at once; the person's answer comes with `settled`.
constexpr int kIntentsCallMs = 10000;
// A relayed call the view gives no deadline (0): a submission waits for its block, a proof for
// the wallet and the node, a challenge for its bond.
constexpr int kRelayUnboundedMs = 600000;
// The reading line settles this long after the last read ends: a refresh asks one read after another.
constexpr int kReadingSettleMs = 400;
// lez_core's sync and accounts are quick reads; a busy wallet is not waited on for long.
constexpr int kLezProbeMs = 3000;
constexpr int kLezWatchMs = 3000;
// How long after lez_core did not answer the account selection it is asked again.
constexpr int kSelectRetryMs = 4000;
// While an account is selected the node's own sends step aside, for this long, renewed this often, for at most this long.
constexpr int kAsideMs = 20000;
constexpr int kAsideRenewMs = 10000;
constexpr int kAsideMostMs = 300000;
// How long a payment's requests wait for the person: as long as the wallet app holds one. Basecamp never opens a
// request it cannot tie to a click, so without this the flow would hang.
constexpr int kPersonMs = 600000;
// How often the open wallet is read while the person switches it in the wallet app.
constexpr int kSwitchEveryMs = 3000;
// How often a payment's depth is read until it can be proven, and how long one read may take: it
// asks the Monero node and LEZ.
constexpr int kDepthEveryMs = 10000;
constexpr int kDepthCallMs = 60000;
// zxmr_module reads each of the wallet's accounts from LEZ to say which cannot sign.
constexpr int kUnusableMs = 10000;

QJsonObject parse(const QString &v) { return QJsonDocument::fromJson(v.toUtf8()).object(); }

QString compact(const QJsonObject &o) { return QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact)); }

QString errorOf(const QJsonObject &r, const QString &fallback) {
    const QString e = r.value(QStringLiteral("error")).toString();
    return e.isEmpty() ? fallback : e;
}

}  // namespace

void ZxmrUiBackend::onContextReady()
{
    // `settled` carries the handle only: the result is pulled with its receipt. Deferred, as a
    // callback runs on the IPC read stack and must not call out synchronously.
    modules().bind_intents(kIntents).onSettled([this](QString handle) {
        QTimer::singleShot(0, this, [this, handle] { fetchResult(handle); });
    });
}

// ── Intents ──────────────────────────────────────────────────────────────

quint64 ZxmrUiBackend::ask(const QString &intent, const QJsonObject &params, Answer answer, int withinMs)
{
    const quint64 id = ++m_askSeq;
    if (!isContextReady()) {
        answer(false, {}, QStringLiteral("unavailable"));
        return id;
    }
    m_openAsks.insert(id);
    if (withinMs > 0)
        QTimer::singleShot(withinMs, this, [this, id, answer] {
            if (withdraw(id)) answer(false, {}, QStringLiteral("timeout"));
        });
    modules().bind_intents(kIntents).requestAsyncResult(intent, compact(params),
        [this, id, answer, intent](logos::AsyncResult<QString> reply) {
            const QJsonObject r = parse(reply.value);
            QTimer::singleShot(0, this, [this, id, answer, intent, r, ok = reply.ok()] {
                const bool made = ok && r.value(QStringLiteral("ok")).toBool();
                const QString handle = r.value(QStringLiteral("handle")).toString();
                const QString receipt = r.value(QStringLiteral("receipt")).toString();
                if (m_openAsks.count(id) == 0) {  // withdrawn before it had a handle
                    if (made) cancelRequest(handle, receipt);
                    return;
                }
                if (!made) {
                    // not_declared, or failed when over intents_module's rate.
                    m_openAsks.erase(id);
                    answer(false, {}, ok ? errorOf(r, QStringLiteral("failed")) : QStringLiteral("unavailable"));
                    return;
                }
                m_asks[handle] = Pending{receipt, answer, intent, id};
                fetchResult(handle);  // it may have settled before this reply
            });
        },
        Timeout(kIntentsCallMs));
    return id;
}

void ZxmrUiBackend::cancelRequest(const QString &handle, const QString &receipt)
{
    modules().bind_intents(kIntents).cancelAsyncResult(handle, receipt, [](logos::AsyncResult<QString>) {}, Timeout(kIntentsCallMs));
}

bool ZxmrUiBackend::withdraw(quint64 ask)
{
    if (m_openAsks.erase(ask) == 0) return false;
    for (auto it = m_asks.begin(); it != m_asks.end(); ++it)
        if (it->second.id == ask) {
            cancelRequest(it->first, it->second.receipt);
            m_asks.erase(it);
            break;
        }
    return true;
}

void ZxmrUiBackend::fetchResult(const QString &handle)
{
    auto it = m_asks.find(handle);
    if (it == m_asks.end()) return;
    modules().bind_intents(kIntents).resultAsyncResult(handle, it->second.receipt,
        [this, handle](logos::AsyncResult<QString> reply) {
            const QJsonObject r = parse(reply.value);
            if (!reply.ok() || r.value(QStringLiteral("state")).toString() != QStringLiteral("settled")) return;
            QTimer::singleShot(0, this, [this, handle, r] {
                auto it = m_asks.find(handle);
                if (it == m_asks.end()) return;
                const Answer answer = it->second.answer;
                m_openAsks.erase(it->second.id);
                m_asks.erase(it);
                const QJsonObject result = r.value(QStringLiteral("result")).toObject();
                answer(result.value(QStringLiteral("ok")).toBool(), result.value(QStringLiteral("data")).toObject(),
                       result.value(QStringLiteral("error")).toString());
            });
        },
        Timeout(kIntentsCallMs));
}

// ── Paying a deposit ─────────────────────────────────────────────────────

bool ZxmrUiBackend::readOrder(const QString &orderJson, Order *out) const
{
    const QJsonObject o = parse(orderJson);
    Order order;
    order.deposit = static_cast<qulonglong>(o.value(QStringLiteral("deposit")).toDouble(-1));
    order.reserve = o.value(QStringLiteral("reserve")).toString();
    order.amount = o.value(QStringLiteral("amount")).toString();
    order.network = o.value(QStringLiteral("network")).toString();
    order.wallet = o.value(QStringLiteral("wallet")).toString();
    order.program = o.value(QStringLiteral("program")).toString();
    order.confirmations = o.value(QStringLiteral("confirmations")).toInt();
    if (o.value(QStringLiteral("deposit")).toDouble(-1) < 0 || order.reserve.isEmpty() || order.network.isEmpty()
        || zxmrpay::xmrOf(order.amount).isEmpty())
        return false;
    *out = order;
    return true;
}

bool ZxmrUiBackend::busy() const
{
    return m_state == QStringLiteral("working") || m_state == QStringLiteral("waiting");
}

void ZxmrUiBackend::publish(const QString &step, const QString &state, const QString &error)
{
    m_step = step;
    m_state = state;
    setPayJson(compact(QJsonObject{
        {QStringLiteral("deposit"), static_cast<double>(m_order.deposit)},
        {QStringLiteral("program"), m_order.program},
        {QStringLiteral("step"), step},
        {QStringLiteral("state"), state},
        {QStringLiteral("wallet"), m_order.wallet},
        {QStringLiteral("requestId"), m_requestId},
        {QStringLiteral("error"), error},
    }));
}

void ZxmrUiBackend::payDeposit(QString orderJson)
{
    // Another payment would forget one that may have gone out: it is settled first (checkSend, usePayment, dismissPay).
    if (busy() || m_state == QStringLiteral("uncertain")) return;
    if (payoutBusy()) {
        publish(QStringLiteral("unlock"), QStringLiteral("failed"), QStringLiteral("a redemption is being paid from the wallet"));
        return;
    }
    if (!readOrder(orderJson, &m_order)) {
        publish(QStringLiteral("unlock"), QStringLiteral("failed"), QStringLiteral("bad order"));
        return;
    }
    ++m_flow;
    m_requestId.clear();
    openThenPrepare();
}

QJsonObject ZxmrUiBackend::readPayWallets(const QString &reserve, const QString &network, bool duties)
{
    auto &b = modules().phi_monero_wallet_backend;
    const QJsonObject status = parse(b.wallet_status());
    const QString open = status.value(QStringLiteral("wallet")).toString();
    QJsonObject receive;
    if (zxmrvault::openProblem(status, open, network).isEmpty()) receive = parse(b.receive_info(0));
    const QJsonObject reserves = zxmrvault::reserveWallets(status, parse(b.list_wallets()), receive, network);
    const bool onDuty = duties && !open.isEmpty()
        && zxmrvault::grantOn(parse(b.automation_status()), kZxmrModule, open).kind == zxmrvault::GrantCheck::Open;
    return zxmrpay::payWallets(reserves, reserve, onDuty, m_lastPayWallet);
}

void ZxmrUiBackend::listPayWallets(QString reserve, QString network)
{
    if (isContextReady()) setPayWalletsJson(compact(readPayWallets(reserve, network, true)));
}

void ZxmrUiBackend::openThenPrepare()
{
    const QString unlock = QStringLiteral("unlock");
    // Only what the choice needs: Basecamp opens a request within 2 s of the click.
    const auto choice = zxmrpay::chooseWallet(readPayWallets(m_order.reserve, m_order.network, false), m_order.wallet);
    if (choice.kind == zxmrpay::WalletChoice::Refused) {
        publish(unlock, QStringLiteral("failed"), choice.why);
        return;
    }
    if (choice.kind == zxmrpay::WalletChoice::Ready) {
        prepareSend();
        return;
    }
    if (choice.kind == zxmrpay::WalletChoice::Switch) {
        askSwitch();
        return;
    }
    publish(unlock, QStringLiteral("waiting"));
    const quint64 flow = m_flow;
    m_ask = ask(kUnlock, QJsonObject{{QStringLiteral("wallet"), m_order.wallet}},
        [this, flow, unlock](bool ok, const QJsonObject &, const QString &error) {
            if (flow != m_flow) return;
            if (!ok) {
                publish(unlock, error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"),
                        zxmrpay::walletProblem(error));
                return;
            }
            const QJsonObject wallets = readPayWallets(m_order.reserve, m_order.network, true);
            setPayWalletsJson(compact(wallets));
            const auto now = zxmrpay::chooseWallet(wallets, m_order.wallet);
            // The review is another request, and Basecamp opens one a click: the person pays with the next.
            if (now.kind == zxmrpay::WalletChoice::Ready) publish(unlock, QStringLiteral("ok"));
            else publish(unlock, QStringLiteral("failed"), now.why.isEmpty() ? QStringLiteral("the wallet did not open") : now.why);
        },
        kPersonMs);
}

// monero.accounts.manage answers once the wallet app is forward, not once a wallet is open: that is read.
void ZxmrUiBackend::askSwitch()
{
    publish(QStringLiteral("unlock"), QStringLiteral("waiting"));
    const quint64 flow = m_flow;
    m_ask = ask(kManage, {}, [this, flow](bool ok, const QJsonObject &, const QString &error) {
        if (flow != m_flow || ok) return;
        publish(QStringLiteral("unlock"), error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"),
                zxmrpay::walletProblem(error));
    });
    awaitSwitch(flow, QDateTime::currentMSecsSinceEpoch() + kPersonMs);
}

void ZxmrUiBackend::awaitSwitch(quint64 flow, qint64 until)
{
    QTimer::singleShot(kSwitchEveryMs, this, [this, flow, until] {
        if (flow != m_flow || m_state != QStringLiteral("waiting")) return;
        const QJsonObject wallets = readPayWallets(m_order.reserve, m_order.network, true);
        setPayWalletsJson(compact(wallets));
        if (zxmrpay::chooseWallet(wallets, m_order.wallet).kind == zxmrpay::WalletChoice::Ready) {
            publish(QStringLiteral("unlock"), QStringLiteral("ok"));
        } else if (QDateTime::currentMSecsSinceEpoch() > until) {
            withdraw(m_ask);
            publish(QStringLiteral("unlock"), QStringLiteral("failed"), zxmrpay::walletProblem(QStringLiteral("timeout")));
        } else {
            awaitSwitch(flow, until);
        }
    });
}

void ZxmrUiBackend::prepareSend()
{
    publish(QStringLiteral("prepare"), QStringLiteral("working"));
    const QJsonObject r = parse(modules().phi_monero_wallet_backend.prepare_send(compact(QJsonObject{
        {QStringLiteral("address"), m_order.reserve},
        {QStringLiteral("amount"), m_order.amount},
    })));
    if (!r.value(QStringLiteral("ok")).toBool()) {
        // Nothing was prepared, so nothing can have been sent.
        const QString why = r.value(QStringLiteral("code")).toString() == QStringLiteral("waiting_for_tor")
                                ? QStringLiteral("the wallet is moving to Tor: pay again in a moment")
                                : errorOf(r, QStringLiteral("phi_monero_wallet_backend did not answer"));
        publish(QStringLiteral("prepare"), QStringLiteral("failed"), why);
        return;
    }
    m_requestId = r.value(QStringLiteral("requestId")).toString();
    // Right away: a preview expires 120 s after it is built.
    publish(QStringLiteral("review"), QStringLiteral("waiting"));
    const quint64 flow = m_flow;
    m_ask = ask(kReview, QJsonObject{{QStringLiteral("requestId"), m_requestId},
                             {QStringLiteral("exactAmount"), zxmrpay::xmrOf(m_order.amount)}},
        [this, flow](bool ok, const QJsonObject &data, const QString &error) {
            if (flow == m_flow) reviewed(ok, data, error);
        },
        kPersonMs);
}

void ZxmrUiBackend::reviewed(bool ok, const QJsonObject &data, const QString &error)
{
    // On a refusal, what the send itself says: failed is no proof nothing was sent.
    const QJsonObject status = ok ? QJsonObject{} : parse(modules().phi_monero_wallet_backend.send_status(m_requestId));
    auto outcome = zxmrpay::afterReview(ok, data.value(QStringLiteral("txids")), error, status);
    // A send the wallet would not cancel is on its way out.
    if (outcome.cancel
        && !parse(modules().phi_monero_wallet_backend.cancel_send(m_requestId)).value(QStringLiteral("ok")).toBool())
        outcome = {zxmrpay::ReviewOutcome::Uncertain, {}, QStringLiteral("the wallet did not cancel the send"), false};
    switch (outcome.kind) {
    case zxmrpay::ReviewOutcome::Sent:
        // The wallet's part is over: another payment can be made while this one is proven.
        m_lastPayWallet = m_order.wallet;
        m_state.clear();
        track(m_order, outcome.txid, QString());
        dismissPay();
        return;
    case zxmrpay::ReviewOutcome::NotSent:
        publish(QStringLiteral("review"),
                error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"),
                outcome.why == error ? zxmrpay::walletProblem(error) : outcome.why);
        return;
    case zxmrpay::ReviewOutcome::Uncertain:
        publish(QStringLiteral("review"), QStringLiteral("uncertain"), outcome.why);
        return;
    }
}

void ZxmrUiBackend::checkSend()
{
    if (m_state != QStringLiteral("uncertain") || m_requestId.isEmpty()) return;
    reviewed(false, {}, QStringLiteral("failed"));
}

void ZxmrUiBackend::cancelPay()
{
    if (m_state != QStringLiteral("waiting")) return;
    withdraw(m_ask);
    const QString cancelled = QStringLiteral("cancelled");
    if (m_step == QStringLiteral("review")) reviewed(false, {}, cancelled);
    else publish(m_step, cancelled, cancelled);
}

// ── Proving a deposit's payment ──────────────────────────────────────────

void ZxmrUiBackend::usePayment(QString orderJson, QString txid, QString txKey)
{
    Order order;
    const QString t = zxmrpay::txidOf(txid), key = txKey.trimmed();
    if (!readOrder(orderJson, &order) || t.isEmpty() || (!key.isEmpty() && !zxmrpay::isTxKey(key))) return;
    const auto it = m_proofs.find(order.deposit);
    if (it != m_proofs.end() && it->second.txid == t) order.wallet = it->second.order.wallet;
    // What the wallet app still shows for this deposit would pay it twice.
    const bool paying = !m_state.isEmpty() && order.deposit == m_order.deposit && order.program == m_order.program;
    if (paying) cancelPay();
    track(order, t, key);
    if (paying) dismissPay();
}

void ZxmrUiBackend::track(const Order &order, const QString &txid, const QString &key)
{
    // One is being sent: a second would be refused, and hide that the first landed.
    if (isProving(order.deposit)) return;
    forgetProof(order.deposit);
    m_proofs[order.deposit] = Proof{order, txid, key, ++m_proofFlow, 0, {}};
    readProgress(order.deposit, m_proofFlow);
}

bool ZxmrUiBackend::isProving(qulonglong deposit) const
{
    const QJsonObject shown = m_proofsShown.value(QString::number(deposit)).toObject();
    return shown.value(QStringLiteral("step")).toString() == QStringLiteral("prove")
        && shown.value(QStringLiteral("state")).toString() == QStringLiteral("working");
}

void ZxmrUiBackend::forgetProof(qulonglong deposit)
{
    if (isProving(deposit)) return;
    dropProof(deposit);
    setProofsJson(compact(m_proofsShown));
}

void ZxmrUiBackend::dropProof(qulonglong deposit)
{
    const auto it = m_proofs.find(deposit);
    if (it != m_proofs.end()) {
        withdraw(it->second.ask);
        m_proofs.erase(it);
    }
    m_proofsShown.remove(QString::number(deposit));
}

void ZxmrUiBackend::keepProofs(QString program)
{
    // Another bridge gives the same numbers to other deposits: nothing of the last one's may be shown or sent there.
    for (const QString &deposit : m_proofsShown.keys())
        if (m_proofsShown.value(deposit).toObject().value(QStringLiteral("program")).toString() != program)
            dropProof(deposit.toULongLong());
    setProofsJson(compact(m_proofsShown));
}

ZxmrUiBackend::Proof *ZxmrUiBackend::proofOf(qulonglong deposit, quint64 flow)
{
    const auto it = m_proofs.find(deposit);
    return it != m_proofs.end() && it->second.flow == flow ? &it->second : nullptr;
}

void ZxmrUiBackend::publishProof(const Proof &proof, const QString &step, const QString &state, const QString &error,
                                 const QString &note)
{
    m_proofsShown.insert(QString::number(proof.order.deposit), QJsonObject{
        {QStringLiteral("deposit"), static_cast<double>(proof.order.deposit)},
        {QStringLiteral("program"), proof.order.program},
        {QStringLiteral("step"), step},
        {QStringLiteral("state"), state},
        {QStringLiteral("wallet"), proof.order.wallet},
        {QStringLiteral("txid"), proof.txid},
        {QStringLiteral("ready"), proof.progress.ready},
        {QStringLiteral("hasKey"), !proof.key.isEmpty()},
        {QStringLiteral("monero"), proof.progress.monero},
        {QStringLiteral("counted"), proof.progress.counted},
        {QStringLiteral("hint"), proof.progress.hint},
        {QStringLiteral("error"), error},
        {QStringLiteral("note"), note},
    });
    setProofsJson(compact(m_proofsShown));
}

// A proof sent before the attestation has the payment deep enough is refused, so its progress is read until it is proven.
void ZxmrUiBackend::readProgress(qulonglong deposit, quint64 flow)
{
    const Proof *p = proofOf(deposit, flow);
    if (!p) return;
    const QString key = QString::number(deposit);
    // What the last read said stays until this one answers.
    if (!m_proofsShown.contains(key)) publishProof(*p, QStringLiteral("confirm"), QStringLiteral("working"));
    const Order order = p->order;
    modules().monero_attestation_module.evidenceAsyncResult(p->txid,
        [this, deposit, flow, order](logos::AsyncResult<QString> e) {
            const auto payment = zxmrpay::paymentOf(e.ok(), zxmrvault::decodeReply(e.value));
            if (!payment.error.isEmpty() || !payment.inBlock || payment.counted >= order.confirmations) {
                showProgress(deposit, flow, payment, {}, {});
                return;
            }
            modules().monero_attestation_module.attestationAsyncResult(QString(),
                [this, deposit, flow, order, payment](logos::AsyncResult<QString> a) {
                    const QJsonObject root = zxmrvault::decodeReply(a.value);
                    const auto heights = zxmrpay::heightsOf(payment, order.confirmations, root);
                    modules().monero_attestation_module.headersAsyncResult(QString(), heights.from, heights.to,
                        [this, deposit, flow, payment, root](logos::AsyncResult<QString> h) {
                            showProgress(deposit, flow, payment, root, zxmrvault::decodeReply(h.value));
                        },
                        Timeout(kDepthCallMs));
                },
                Timeout(kDepthCallMs));
        },
        Timeout(kDepthCallMs));
}

void ZxmrUiBackend::showProgress(qulonglong deposit, quint64 flow, const zxmrpay::Payment &payment,
                                 const QJsonObject &attestation, const QJsonObject &headers)
{
    QTimer::singleShot(0, this, [this, deposit, flow, payment, attestation, headers] {
        Proof *p = proofOf(deposit, flow);
        if (!p) return;
        // A read that failed says nothing new of the depth.
        if (payment.error.isEmpty())
            p->progress = zxmrpay::progressOf(payment, p->order.confirmations, p->order.network, attestation, headers,
                                              QDateTime::currentMSecsSinceEpoch());
        const QJsonObject shown = m_proofsShown.value(QString::number(deposit)).toObject();
        const QString step = shown.value(QStringLiteral("step")).toString();
        if (step == QStringLiteral("confirm"))
            publishProof(*p, step, p->progress.ready ? QStringLiteral("ready") : QStringLiteral("working"), QString(), payment.error);
        else if (!isProving(deposit))  // the key was asked for, or the proof refused: that stays said
            publishProof(*p, step, shown.value(QStringLiteral("state")).toString(), shown.value(QStringLiteral("error")).toString());
        QTimer::singleShot(kDepthEveryMs, this, [this, deposit, flow] { readProgress(deposit, flow); });
    });
}

void ZxmrUiBackend::prove(qulonglong deposit)
{
    const auto it = m_proofs.find(deposit);
    if (it == m_proofs.end() || !it->second.progress.ready) return;
    const QString state = m_proofsShown.value(QString::number(deposit)).toObject().value(QStringLiteral("state")).toString();
    if (state == QStringLiteral("working") || state == QStringLiteral("waiting")) return;
    Proof &proof = it->second;
    if (!proof.key.isEmpty()) {
        proveNow(proof);
        return;
    }
    publishProof(proof, QStringLiteral("key"), QStringLiteral("waiting"));
    QJsonObject params{{QStringLiteral("txid"), proof.txid}};
    if (!proof.order.wallet.isEmpty()) params.insert(QStringLiteral("wallet"), proof.order.wallet);
    const quint64 flow = proof.flow;
    proof.ask = ask(kTxKey, params,
        [this, deposit, flow](bool ok, const QJsonObject &data, const QString &error) {
            Proof *p = proofOf(deposit, flow);
            if (!p) return;
            const QString key = data.value(QStringLiteral("txKey")).toString();
            if (ok && zxmrpay::isTxKey(key) && zxmrpay::txidOf(data.value(QStringLiteral("txid")).toString()) == p->txid) {
                p->key = key;
                proveNow(*p);
                return;
            }
            publishProof(*p, QStringLiteral("key"),
                         error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"),
                         ok ? QStringLiteral("the wallet's answer is not this transaction's key") : zxmrpay::walletProblem(error));
        },
        kPersonMs);
}

void ZxmrUiBackend::cancelProve(qulonglong deposit)
{
    const auto it = m_proofs.find(deposit);
    if (it != m_proofs.end() && withdraw(it->second.ask))
        publishProof(it->second, QStringLiteral("key"), QStringLiteral("cancelled"), QStringLiteral("cancelled"));
}

void ZxmrUiBackend::proveNow(const Proof &proof)
{
    publishProof(proof, QStringLiteral("prove"), QStringLiteral("working"));
    // prove_deposit is a job: it builds the evidence and waits for the transaction's block in the
    // background, and this follows it (followJob), saying in `note` what it is doing.
    followJob(
        [this, proof](JobReply reply) {
            modules().zxmr_module.prove_depositAsyncResult(proof.order.deposit, proof.txid, proof.order.reserve, proof.key, QString(),
                [reply](logos::AsyncResult<QString> r) { reply(r.ok(), zxmrvault::decodeReply(r.value)); },
                Timeout(zxmrjob::kStartMs));
        },
        [this, proof] { return proofOf(proof.order.deposit, proof.flow) != nullptr; },
        [this, proof](const QString &note, bool) { publishProof(proof, QStringLiteral("prove"), QStringLiteral("working"), QString(), note); },
        [this, proof](bool answered, const QJsonObject &r) {
            if (!answered)
                publishProof(proof, QStringLiteral("prove"), QStringLiteral("failed"), QStringLiteral("zxmr_module did not answer"));
            else if (!r.value(QStringLiteral("ok")).toBool())
                publishProof(proof, QStringLiteral("prove"), QStringLiteral("failed"), errorOf(r, QStringLiteral("not proven")));
            else {
                publishProof(proof, QStringLiteral("done"), QStringLiteral("ok"), QString(), r.value(QStringLiteral("sent")).toString());
                m_proofs.erase(proof.order.deposit);
            }
        });
}

void ZxmrUiBackend::dismissPay()
{
    if (busy()) return;
    ++m_flow;
    m_requestId.clear();
    m_state.clear();
    setPayJson(QString());
}

// ── Paying a redemption ──────────────────────────────────────────────────
//
// The operator owes the redeemer XMR from the vault's reserve. The wallet app shows the payment and
// the person confirms it there, as for a deposit; zxmr_module then proves it (justify_spend, which
// the view calls). The program learns of a payment only from its proof, minutes later, so this
// backend keeps its own record of what it asked the wallet to send (payout_logic.h).

bool ZxmrUiBackend::payoutBusy() const
{
    return m_payoutState == QStringLiteral("working") || m_payoutState == QStringLiteral("waiting");
}

void ZxmrUiBackend::publishPayout(const QString &step, const QString &state, const QString &error)
{
    m_payoutState = state;
    setPayoutJson(compact(QJsonObject{
        {QStringLiteral("redemption"), static_cast<double>(m_payout.redemption)},
        {QStringLiteral("step"), step},
        {QStringLiteral("state"), state},
        {QStringLiteral("wallet"), m_payoutWallet},
        {QStringLiteral("txid"), m_payoutTxid},
        {QStringLiteral("error"), error},
    }));
}

QString ZxmrUiBackend::payoutsPath() const
{
    const QString dir = QString::fromStdString(instancePersistencePath());
    return dir.isEmpty() ? QString() : QDir(dir).filePath(QStringLiteral("payouts.json"));
}

zxmrpayout::Records ZxmrUiBackend::loadPayouts() const
{
    const QString path = payoutsPath();
    if (path.isEmpty()) return {false, {}};
    QFile file(path);
    if (!file.exists()) return zxmrpayout::readRecords(false, {});
    if (!file.open(QIODevice::ReadOnly)) return {false, {}};
    return zxmrpayout::readRecords(true, file.readAll());
}

bool ZxmrUiBackend::savePayouts(const QJsonObject &all)
{
    const QString path = payoutsPath();
    if (path.isEmpty()) return false;
    QSaveFile file(path);
    const QByteArray bytes = zxmrpayout::writeRecords(all);
    return file.open(QIODevice::WriteOnly) && file.write(bytes) == bytes.size() && file.commit();
}

void ZxmrUiBackend::readPayouts(QString program)
{
    const auto records = loadPayouts();
    setPayoutsJson(compact(QJsonObject{
        {QStringLiteral("state"), records.ok ? QStringLiteral("ok") : QStringLiteral("failed")},
        {QStringLiteral("error"), records.ok ? QString() : QStringLiteral("zXMR's record of the payments made cannot be read")},
        {QStringLiteral("program"), program},
        {QStringLiteral("payouts"), zxmrpayout::ofProgram(records.all, program)},
    }));
}

void ZxmrUiBackend::payRedemption(QString orderJson)
{
    if (payoutBusy()) return;
    zxmrpayout::Order order;
    QString why = zxmrpayout::readOrder(orderJson, &order);
    ++m_payoutFlow;
    m_payout = order;
    m_payoutWallet.clear();
    m_payoutRequest.clear();
    m_payoutTxid.clear();
    if (why.isEmpty() && busy()) why = QStringLiteral("a deposit is being paid from the wallet");
    if (why.isEmpty() && !isContextReady()) why = QStringLiteral("zXMR's backend is not connected yet: try again");
    if (why.isEmpty()) why = zxmrpayout::payProblem(loadPayouts(), order);
    if (!why.isEmpty()) {
        publishPayout(QStringLiteral("unlock"), QStringLiteral("failed"), why);
        return;
    }
    // Only the reserve wallet: another wallet's payment could not be told from a gift.
    auto &b = modules().phi_monero_wallet_backend;
    const QJsonObject status = parse(b.wallet_status());
    QJsonObject receive;
    if (zxmrvault::openProblem(status, status.value(QStringLiteral("wallet")).toString(), order.network).isEmpty())
        receive = parse(b.receive_info(0));
    m_payoutWallet = zxmrgrant::walletOfReserve(
        zxmrvault::reserveWallets(status, parse(b.list_wallets()), receive, order.network), order.reserve);
    if (m_payoutWallet.isEmpty()) {
        publishPayout(QStringLiteral("unlock"), QStringLiteral("needs_wallet"),
                      QStringLiteral("zXMR cannot tell which Monero wallet holds the vault's reserve"));
        return;
    }
    if (zxmrvault::openProblem(status, m_payoutWallet, order.network).isEmpty()) {
        preparePayout();
        return;
    }
    publishPayout(QStringLiteral("unlock"), QStringLiteral("waiting"));
    const quint64 flow = m_payoutFlow;
    ask(kUnlock, QJsonObject{{QStringLiteral("wallet"), m_payoutWallet}},
        [this, flow](bool ok, const QJsonObject &, const QString &error) {
            if (flow != m_payoutFlow) return;
            if (!ok) {
                publishPayout(QStringLiteral("unlock"),
                              error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"), error);
                return;
            }
            const QString problem = zxmrvault::openProblem(parse(modules().phi_monero_wallet_backend.wallet_status()),
                                                          m_payoutWallet, m_payout.network);
            if (!problem.isEmpty()) {
                publishPayout(QStringLiteral("unlock"), QStringLiteral("failed"), problem);
                return;
            }
            preparePayout();
        });
}

void ZxmrUiBackend::preparePayout()
{
    publishPayout(QStringLiteral("prepare"), QStringLiteral("working"));
    const QJsonObject r = parse(modules().phi_monero_wallet_backend.prepare_send(compact(QJsonObject{
        {QStringLiteral("address"), m_payout.address},
        {QStringLiteral("amount"), m_payout.amount},
    })));
    if (!r.value(QStringLiteral("ok")).toBool()) {
        const QString why = r.value(QStringLiteral("code")).toString() == QStringLiteral("waiting_for_tor")
                                ? QStringLiteral("the wallet is moving to Tor: pay again in a moment")
                                : errorOf(r, QStringLiteral("phi_monero_wallet_backend did not answer"));
        publishPayout(QStringLiteral("prepare"), QStringLiteral("failed"), why);
        return;
    }
    m_payoutRequest = r.value(QStringLiteral("requestId")).toString();
    // Noted before the wallet can send: from here on, a restart must not offer to pay it again.
    const auto records = loadPayouts();
    if (!records.ok || !savePayouts(zxmrpayout::withAsked(records.all, m_payout))) {
        modules().phi_monero_wallet_backend.cancel_send(m_payoutRequest);
        publishPayout(QStringLiteral("prepare"), QStringLiteral("failed"),
                      QStringLiteral("zXMR could not note the payment on this computer, so it did not ask the wallet to send it"));
        return;
    }
    publishPayout(QStringLiteral("review"), QStringLiteral("waiting"));
    const quint64 flow = m_payoutFlow;
    ask(kReview, QJsonObject{{QStringLiteral("requestId"), m_payoutRequest},
                             {QStringLiteral("exactAmount"), zxmrpay::xmrOf(m_payout.amount)}},
        [this, flow](bool ok, const QJsonObject &data, const QString &error) {
            if (flow == m_payoutFlow) payoutReviewed(ok, data, error);
        });
}

void ZxmrUiBackend::payoutReviewed(bool ok, const QJsonObject &data, const QString &error, bool again)
{
    QJsonObject status = ok ? QJsonObject{} : parse(modules().phi_monero_wallet_backend.send_status(m_payoutRequest));
    if (!zxmrpayout::sameSend(status, m_payout, again)) status = {};
    auto outcome = zxmrpay::afterReview(ok, data.value(QStringLiteral("txids")), error, status);
    // A send the wallet would not cancel is on its way out.
    if (outcome.cancel
        && !parse(modules().phi_monero_wallet_backend.cancel_send(m_payoutRequest)).value(QStringLiteral("ok")).toBool())
        outcome = {zxmrpay::ReviewOutcome::Uncertain, {}, QStringLiteral("the wallet did not cancel the send"), false};
    // A record that cannot be read is left alone: writing over it would forget the other payments.
    const auto records = loadPayouts();
    const QString step = QStringLiteral("review");
    switch (outcome.kind) {
    case zxmrpay::ReviewOutcome::Sent: {
        m_payoutTxid = outcome.txid;
        const bool noted = records.ok && savePayouts(zxmrpayout::withPaid(records.all, m_payout, m_payoutTxid, QDateTime::currentMSecsSinceEpoch()));
        readPayouts(m_payout.program);
        // Not noted, the record still says "asked", so it is not offered again: the person enters the id.
        if (noted) publishPayout(QStringLiteral("done"), QStringLiteral("ok"));
        else
            publishPayout(QStringLiteral("done"), QStringLiteral("failed"),
                          QStringLiteral("paid in %1, but zXMR could not note it on this computer: keep this transaction id").arg(m_payoutTxid));
        return;
    }
    case zxmrpay::ReviewOutcome::NotSent:
        if (records.ok) savePayouts(zxmrpayout::without(records.all, m_payout));
        readPayouts(m_payout.program);
        publishPayout(step, error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"), outcome.why);
        return;
    case zxmrpay::ReviewOutcome::Uncertain:
        readPayouts(m_payout.program);
        publishPayout(step, QStringLiteral("uncertain"), outcome.why);
        return;
    }
}

void ZxmrUiBackend::checkPayout()
{
    if (m_payoutState != QStringLiteral("uncertain") || m_payoutRequest.isEmpty()) return;
    payoutReviewed(false, {}, QStringLiteral("failed"), true);
}

void ZxmrUiBackend::notePayout(QString orderJson, QString txid)
{
    if (payoutBusy()) return;
    zxmrpayout::Order order;
    QString why = zxmrpayout::readOrder(orderJson, &order);
    const QString t = zxmrpay::txidOf(txid);
    if (why.isEmpty() && t.isEmpty()) why = QStringLiteral("a transaction id is 64 hexadecimal digits");
    const auto records = loadPayouts();
    if (why.isEmpty() && !records.ok) why = zxmrpayout::payProblem(records, order);
    if (why.isEmpty() && !savePayouts(zxmrpayout::withPaid(records.all, order, t, 0)))
        why = QStringLiteral("zXMR could not note the payment on this computer");
    ++m_payoutFlow;
    m_payout = order;
    m_payoutTxid = why.isEmpty() ? t : QString();
    if (why.isEmpty()) readPayouts(order.program);
    publishPayout(QStringLiteral("done"), why.isEmpty() ? QStringLiteral("ok") : QStringLiteral("failed"), why);
}

void ZxmrUiBackend::forgetPayout(QString orderJson)
{
    if (payoutBusy()) return;
    zxmrpayout::Order order;
    QString why = zxmrpayout::readOrder(orderJson, &order);
    const auto records = loadPayouts();
    if (why.isEmpty() && !records.ok) why = zxmrpayout::payProblem(records, order);
    if (why.isEmpty() && !savePayouts(zxmrpayout::without(records.all, order)))
        why = QStringLiteral("zXMR could not change its record of the payment");
    ++m_payoutFlow;
    m_payout = order;
    m_payoutTxid.clear();
    if (!why.isEmpty()) {
        publishPayout(QStringLiteral("done"), QStringLiteral("failed"), why);
        return;
    }
    m_payoutState.clear();
    setPayoutJson(QString());
    readPayouts(order.program);
}

// ── Choosing an address; the wallet app ──────────────────────────────────

void ZxmrUiBackend::chooseAddress(QString label)
{
    setAddressJson(compact(QJsonObject{{QStringLiteral("state"), QStringLiteral("asking")}}));
    ask(kReceive, QJsonObject{{QStringLiteral("label"), label.left(64)}, {QStringLiteral("fresh"), true}},
        [this](bool ok, const QJsonObject &data, const QString &error) {
            QJsonObject out = ok ? data : QJsonObject{{QStringLiteral("error"), error}};
            out.insert(QStringLiteral("state"), ok ? QStringLiteral("ok")
                                                   : error == QStringLiteral("cancelled") ? QStringLiteral("cancelled")
                                                                                          : QStringLiteral("failed"));
            setAddressJson(compact(out));
        });
}

void ZxmrUiBackend::chooseReserve(QString network)
{
    setReservePickJson(compact(QJsonObject{{QStringLiteral("state"), QStringLiteral("asking")}}));
    // The reserve is a wallet's primary address (its spend key signs for it): the wallet app is told so.
    ask(kReceive, QJsonObject{{QStringLiteral("label"), QStringLiteral("zXMR reserve")}, {QStringLiteral("primary"), true}},
        [this, network](bool ok, const QJsonObject &data, const QString &error) {
            const QJsonObject pick = zxmrvault::reservePick(ok, data, error, network);
            setReservePickJson(compact(pick));
            // The wallets and their addresses as the wallet app has them now.
            if (pick.value(QStringLiteral("state")).toString() == QLatin1String("ok")) listReserveWallets(network);
        });
}

// ── Selecting a LEZ account for a role ───────────────────────────────────
//
// The draft LIP 601's `lez.accounts.select` is what the LEZ wallet is asked: the person chooses in
// their wallet and its receipt names the account (select_logic.h). intents_module does not say which
// providers exist (asking would reveal what is installed), so the request is raised and its answer
// decides: `unavailable` means no module provides it, and only then zXMR answers the same request itself
// from lez_core's accounts (reads only: no password, nothing signed) and the view lists what is offered.
// The pinned LEZ App (1.5.0) provides only `lez.choose_deposit_account`, a deposit address that does not
// fit, so today that is every time. Either way the one picked goes through `picked`, so the view and the
// module see one shape; this fallback goes when a wallet app provides the intent. Nothing is preselected,
// and zxmr_module's `choose_account` is the view's next call, after the person has seen what the change does.

void ZxmrUiBackend::selectAccount(QString role, QString moneroNetwork)
{
    dropSelectIntent();
    m_asideHeld = false;
    m_selectRole = role;
    m_selectOffered = QJsonArray();
    m_selectVia = QStringLiteral("wallet");
    m_selectNote.clear();
    m_selectRetry = nullptr;
    m_selectRetrying = false;
    const quint64 seq = ++m_selectSeq;
    // The chain is the LEZ network's, not zXMR's Monero one (until the wallet says, its default).
    m_selectNetwork = zxmrselect::lezNetwork(QString(), moneroNetwork);
    publishSelect(zxmrselect::asking(role, m_selectNetwork));
    if (!isContextReady()) {
        publishSelect(zxmrselect::choosing(role, m_selectNetwork, {}, true, QStringLiteral("zXMR is not ready yet: try again in a moment.")));
        return;
    }
    // The LEZ network the wallet is on, named as the LEZ App names it, from the sequencer lez_core is set to.
    modules().lez_core.get_sequencer_addrAsyncResult(
        [this, seq, role, moneroNetwork](logos::AsyncResult<QString> reply) {
            if (seq != m_selectSeq) return;
            m_selectNetwork = zxmrselect::lezNetwork(reply.ok() ? reply.value : QString(), moneroNetwork);
            raiseSelect(seq, role, m_selectNetwork);
        },
        Timeout(kLezProbeMs));
}

// What the view shows of the selection; while it needs the wallet, the node's own sends (the header pushes, the
// oracle's posts) step aside: lez_core serves one call at a time, and a catch-up keeps it busy for hours.
void ZxmrUiBackend::publishSelect(const QJsonObject &selection)
{
    setAccountSelectJson(compact(selection));
    const bool chosen = m_selectState == QLatin1String("ok");
    m_selectState = selection.value(QStringLiteral("state")).toString();
    const bool needed = zxmrselect::needsWallet(selection);
    if (needed == m_asideHeld) return;
    m_asideHeld = needed;
    if (!m_aside) {
        m_aside = new QTimer(this);
        m_aside->setInterval(kAsideRenewMs);
        connect(m_aside, &QTimer::timeout, this, [this] {
            // A dialog left open does not hold the headers back for good.
            if (m_asideSince.elapsed() < kAsideMostMs) stepAside(kAsideMs);
            else m_aside->stop();
        });
    }
    m_asideSince.start();
    if (needed) m_aside->start();
    else m_aside->stop();
    // An account was chosen: the last request lapses by itself, so that the page first reads what the account holds.
    if (needed || !chosen) stepAside(needed ? kAsideMs : 0);
}

void ZxmrUiBackend::stepAside(int ms)
{
    if (!isContextReady()) return;
    // Best effort: a module that does not answer only leaves the wallet busier.
    const auto ignore = [](logos::AsyncResult<QString>) {};
    modules().monero_attestation_module.step_asideAsyncResult(ms, ignore, Timeout(kLezProbeMs));
    modules().zxmr_module.step_asideAsyncResult(ms, ignore, Timeout(kLezProbeMs));
}

// Ask the wallet; what answers decides.
void ZxmrUiBackend::raiseSelect(quint64 seq, const QString &role, const QString &network)
{
    publishSelect(zxmrselect::asking(role, network));
    ask(zxmrselect::intent(), zxmrselect::params(role, network), [this, seq, role, network](bool ok, const QJsonObject &data, const QString &error) {
        // A newer selection, or one cancelled, makes this answer stale.
        if (seq != m_selectSeq) return;
        if (zxmrselect::fallsBack(ok, error)) {
            // Nothing provides the intent, or the wallet could not serve it (a chain it does not serve): zXMR's own list, with
            // a quiet note when the wallet was asked. The person's `cancelled` is not here: it is final.
            m_selectNote = zxmrselect::fallbackNote(error, zxmrselect::chain(network));
            listAccounts(seq, role, network);
            return;
        }
        if (!ok) {
            publishSelect(zxmrselect::refused(role, error));
            return;
        }
        const zxmrselect::Receipt receipt = zxmrselect::readReceipt(network, data, true, true);
        if (!receipt.error.isEmpty()) {
            publishSelect(zxmrselect::failed(role, receipt.error));
            return;
        }
        // Only an account the wallet that signs holds is one to act as: what the wallet names is checked against lez_core's.
        checkNamed(seq, role, network, receipt);
    });
}

// The account the wallet named is one lez_core holds as a public account. When lez_core does not answer, the read is
// kept (`m_selectRetry`) so "Check again" makes only it again, with the wallet's receipt.
void ZxmrUiBackend::checkNamed(quint64 seq, const QString &role, const QString &network, const zxmrselect::Receipt &receipt)
{
    modules().lez_core.list_accountsAsyncResult(
        [this, seq, role, network, receipt](logos::AsyncResult<QVariantList> reply) {
            if (seq != m_selectSeq) return;
            const QString ref = receipt.accounts.at(0).toObject().value(QStringLiteral("ref")).toString();
            QString why;
            const QString account = zxmrselect::accountOfCaip10(network, ref, &why);
            if (!reply.ok()) {
                publishFailed(zxmrselect::unreadAccounts(role, QString::fromStdString(reply.error.code)),
                              [this, seq, role, network, receipt] { checkNamed(seq, role, network, receipt); });
            } else if (!zxmrselect::holds(reply.value, account)) {
                m_selectRetry = nullptr;
                m_selectRetrying = false;
                publishSelect(zxmrselect::failed(role, QStringLiteral("The LEZ wallet named an account that zXMR's wallet does not hold as a public account, so it cannot act as it. Select again.")));
            } else {
                m_selectRetry = nullptr;
                m_selectRetrying = false;
                m_selectOffered = receipt.accounts;
                m_selectNote = receipt.note;
                publishSelect(zxmrselect::picked(role, network, receipt.accounts, ref, m_selectVia, m_selectNote));
            }
        },
        Timeout(kLezProbeMs));
}

// A read that failed and can be made again: published as it is, with the read kept for `retryAccountSelect`. One
// lez_core did not answer (it answers nothing while it sends a transaction) is made again by itself.
void ZxmrUiBackend::publishFailed(const QJsonObject &failed, std::function<void()> retry)
{
    m_selectFailed = failed;
    m_selectRetry = std::move(retry);
    m_selectRetrying = false;
    publishSelect(failed);
    if (failed.value(QStringLiteral("kind")).toString() != QLatin1String("timeout")) return;
    QTimer::singleShot(kSelectRetryMs, this, [this, failure = ++m_selectFailures, seq = m_selectSeq] {
        // Not when the person checked again meanwhile, selected another or cancelled.
        if (failure == m_selectFailures && seq == m_selectSeq) retryAccountSelect();
    });
}

// "Check again" on a read that failed: only that read is made again, in place. The failed state stays as it is,
// marked `retrying`, so the dialog keeps its size and its words until the answer comes.
void ZxmrUiBackend::retryAccountSelect()
{
    if (m_selectRole.isEmpty() || !m_selectRetry || m_selectRetrying) return;
    m_selectRetrying = true;
    publishSelect(zxmrselect::retrying(m_selectFailed));
    const std::function<void()> again = m_selectRetry;
    again();
}

// No wallet app provides the intent, or it could not serve it: the same answer from lez_core's accounts, listed for the
// person to pick from (`m_selectNote`: the quiet line saying why, if the wallet was asked).
void ZxmrUiBackend::listAccounts(quint64 seq, const QString &role, const QString &network)
{
    m_selectVia = QStringLiteral("zxmr");
    const QString note = m_selectNote;
    // Read again in place (`retryAccountSelect`): what the dialog shows stays until the answer.
    if (!m_selectRetrying) publishSelect(zxmrselect::asking(role, network, m_selectVia, note));
    modules().lez_core.list_accountsAsyncResult(
        [this, seq, role, network, note](logos::AsyncResult<QVariantList> reply) {
            // A newer selection, or one cancelled, makes this answer stale.
            if (seq != m_selectSeq) return;
            const auto publish = [this, seq, role, network, note, ok = reply.ok(), code = QString::fromStdString(reply.error.code)](QVariantList rows) {
                if (seq != m_selectSeq) return;
                const QJsonObject out = zxmrselect::choosing(role, network, ok ? rows : QVariantList(), !ok, QString(), note, code);
                m_selectOffered = out.value(QStringLiteral("accounts")).toArray();
                if (out.value(QStringLiteral("state")).toString() == QLatin1String("failed")) {
                    publishFailed(out, [this, seq, role, network] { listAccounts(seq, role, network); });
                } else {
                    m_selectRetry = nullptr;
                    m_selectRetrying = false;
                    publishSelect(out);
                }
            };
            if (reply.ok()) markUnusable(reply.value, [this, publish](QVariantList rows) { nameAccounts(rows, publish); });
            else publish({});
        },
        Timeout(kLezProbeMs));
}

// The names the person gave the wallet's accounts, which the LEZ App shows: lez_core keeps them as labels
// (get_all_labels_for_account) and list_accounts does not carry them. Each public account's are read (at most
// the picker's 24, in the wallet's order) and put in the row's `name`, as the LEZ App does; an account
// whose labels cannot be read keeps none, and is listed by the LEZ App's default name. Reads only.
void ZxmrUiBackend::nameAccounts(QVariantList rows, std::function<void(QVariantList)> done)
{
    QList<int> todo;
    for (int i = 0; i < rows.size() && todo.size() < 24; ++i) {
        const QVariantMap row = rows.at(i).toMap();
        if (row.value(QStringLiteral("is_public")).toBool() && !row.value(QStringLiteral("account_id")).toString().isEmpty()) todo.append(i);
    }
    if (todo.isEmpty()) {
        done(rows);
        return;
    }
    auto named = std::make_shared<QVariantList>(rows);
    auto left = std::make_shared<int>(todo.size());
    for (const int i : todo) {
        const QString id = rows.at(i).toMap().value(QStringLiteral("account_id")).toString();
        modules().lez_core.get_all_labels_for_accountAsyncResult(
            id, false,
            [named, left, i, done](logos::AsyncResult<QStringList> reply) {
                if (reply.ok()) {
                    const QString text = zxmrselect::labelText(reply.value);
                    if (!text.isEmpty()) {
                        QVariantMap row = named->at(i).toMap();
                        row.insert(QStringLiteral("name"), text);
                        (*named)[i] = row;
                    }
                }
                if (--*left == 0) done(*named);
            },
            Timeout(kLezProbeMs));
    }
}

// The accounts that cannot sign (a program's, or one the wallet has no key for) are said by zxmr_module, in the
// row's `unusable`. Without its answer in time the accounts are listed as they are: account_change refuses them too.
void ZxmrUiBackend::markUnusable(QVariantList rows, std::function<void(QVariantList)> done)
{
    const QStringList ids = zxmrselect::publicIds(rows);
    if (ids.isEmpty()) {
        done(rows);
        return;
    }
    modules().zxmr_module.unusable_accountsAsyncResult(
        QString::fromUtf8(QJsonDocument(QJsonArray::fromStringList(ids)).toJson(QJsonDocument::Compact)),
        [rows, done](logos::AsyncResult<QString> reply) {
            const QJsonObject answer = reply.ok() ? zxmrvault::decodeReply(reply.value) : QJsonObject();
            done(zxmrselect::withUnusable(rows, answer.value(QStringLiteral("result")).toObject()));
        },
        Timeout(kUnusableMs));
}

void ZxmrUiBackend::pickAccount(QString ref)
{
    if (m_selectRole.isEmpty()) return;
    // Only what the fallback listed is picked from here: a wallet's pick is made when its receipt is read.
    publishSelect(zxmrselect::picked(m_selectRole, m_selectNetwork, m_selectOffered, ref, m_selectVia, m_selectNote));
}

// The wallet is no longer asked: its chooser, open or still waiting for lez_core, goes with the request.
void ZxmrUiBackend::dropSelectIntent()
{
    for (auto it = m_asks.begin(); it != m_asks.end();) {
        if (it->second.intent != zxmrselect::intent()) {
            ++it;
            continue;
        }
        cancelRequest(it->first, it->second.receipt);
        m_openAsks.erase(it->second.id);
        it = m_asks.erase(it);
    }
}

void ZxmrUiBackend::cancelAccountSelect()
{
    dropSelectIntent();
    ++m_selectSeq;
    m_selectOffered = QJsonArray();
    m_selectRetry = nullptr;
    m_selectRetrying = false;
    if (m_selectRole.isEmpty()) return;
    publishSelect(zxmrselect::cancelled(m_selectRole));
    m_selectRole.clear();
}

void ZxmrUiBackend::manageWallets()
{
    setManageJson(compact(QJsonObject{{QStringLiteral("state"), QStringLiteral("asking")}}));
    ask(kManage, {}, [this](bool ok, const QJsonObject &, const QString &error) {
        setManageJson(compact(QJsonObject{{QStringLiteral("state"), ok ? QStringLiteral("ok") : QStringLiteral("failed")},
                                          {QStringLiteral("error"), error}}));
    });
}

// ── Letting zxmr_module use the reserve wallet ───────────────────────────
//
// monero.wallet.automate: the wallet app opens the wallet itself if it is closed (its password
// prompt, in its own sheet), shows one review and the person allows or declines. zXMR never sees a
// password and never grants anything itself. The scope asked is `duties` (src/grant_logic.h says
// why), and whatever the answer, the wallet backend's own automation_status is read afterwards:
// what is shown as granted is what that shows.

void ZxmrUiBackend::refreshTimeZone()
{
    if (!isContextReady()) return;
    const QJsonObject config = parse(modules().zxmr_module.get_config()).value(QStringLiteral("result")).toObject();
    // A module that does not answer leaves the zone as it was.
    if (config.contains(QStringLiteral("timeZone"))) zxmrtime::setZone(config.value(QStringLiteral("timeZone")).toString());
}

void ZxmrUiBackend::automate(const QString &wallet)
{
    if (m_automating) return;
    refreshTimeZone();
    if (wallet.isEmpty()) {
        setAutomateJson(compact(zxmrgrant::unknownWallet(QString())));
        return;
    }
    if (!isContextReady()) {
        setAutomateJson(compact(zxmrgrant::outcome(wallet, false, {}, QStringLiteral("unavailable"), false, {})));
        return;
    }
    m_automating = true;
    setAutomateJson(compact(zxmrgrant::asking(wallet)));
    ask(kAutomate, zxmrgrant::request(wallet), [this, wallet](bool ok, const QJsonObject &data, const QString &error) {
        m_automating = false;
        refreshTimeZone();
        // The status decides what is said, also after an ok: nothing is claimed that it does not show.
        const QJsonObject status = parse(modules().phi_monero_wallet_backend.automation_status());
        setAutomateJson(compact(zxmrgrant::outcome(wallet, ok, data, error, !status.isEmpty(), status)));
    });
}

void ZxmrUiBackend::automateWallet(QString wallet)
{
    automate(wallet);
}

void ZxmrUiBackend::automateReserve(QString address, QString network)
{
    if (m_automating) return;
    if (!isContextReady()) {
        setAutomateJson(compact(zxmrgrant::outcome(QString(), false, {}, QStringLiteral("unavailable"), false, {})));
        return;
    }
    refreshTimeZone();
    auto &b = modules().phi_monero_wallet_backend;
    const QJsonObject status = parse(b.wallet_status());
    QJsonObject receive;
    if (zxmrvault::openProblem(status, status.value(QStringLiteral("wallet")).toString(), network).isEmpty())
        receive = parse(b.receive_info(0));
    const QString wallet = zxmrgrant::walletOfReserve(zxmrvault::reserveWallets(status, parse(b.list_wallets()), receive, network), address);
    if (wallet.isEmpty()) {
        setAutomateJson(compact(zxmrgrant::unknownWallet(address)));
        return;
    }
    automate(wallet);
}

void ZxmrUiBackend::checkAutomation(QString wallet)
{
    if (m_automating || wallet.isEmpty() || !isContextReady()) return;
    refreshTimeZone();
    const QJsonObject status = parse(modules().phi_monero_wallet_backend.automation_status());
    setAutomateJson(compact(zxmrgrant::checked(wallet, !status.isEmpty(), status)));
}

// ── Opening a vault ──────────────────────────────────────────────────────
//
// The reserve wallet signs the reserve message with its spend key. No intent of the Monero wallet
// app signs a message yet, so the signature is made by zxmr_module inside register_vault, through
// phi_monero_wallet_backend's automation (sign_message on a wallet granted to zxmr_module, open): the
// wallet's owner granted it in the wallet app, and no password crosses zXMR. Without that grant
// register_vault would need the password, which this backend never asks for.

bool ZxmrUiBackend::vaultBusy() const
{
    return m_vaultState == QStringLiteral("working") || m_vaultState == QStringLiteral("waiting");
}

void ZxmrUiBackend::publishVault(const QString &step, const QString &state, const QString &error, const QString &note,
                                 const QJsonObject &refusal, bool unsure)
{
    m_vaultState = state;
    setVaultJson(compact(QJsonObject{
        {QStringLiteral("market"), static_cast<double>(m_vault.market)},
        {QStringLiteral("step"), step},
        {QStringLiteral("state"), state},
        {QStringLiteral("wallet"), m_vault.wallet},
        {QStringLiteral("reserve"), m_vault.reserve},
        {QStringLiteral("error"), error},
        {QStringLiteral("note"), note},
        {QStringLiteral("refusal"), refusal.isEmpty() ? QJsonValue() : QJsonValue(refusal)},
        {QStringLiteral("unsure"), unsure},
    }));
}

void ZxmrUiBackend::publishReserves(const QJsonObject &status, const QJsonObject &wallets, const QString &network)
{
    QJsonObject receive;
    if (zxmrvault::openProblem(status, status.value(QStringLiteral("wallet")).toString(), network).isEmpty())
        receive = parse(modules().phi_monero_wallet_backend.receive_info(0));
    setReserveJson(compact(zxmrvault::reserveWallets(status, wallets, receive, network)));
}

void ZxmrUiBackend::listReserveWallets(QString network)
{
    if (!isContextReady()) {
        setReserveJson(compact(QJsonObject{{QStringLiteral("state"), QStringLiteral("failed")},
                                           {QStringLiteral("error"), QStringLiteral("zXMR's backend is not connected yet: try again")},
                                           {QStringLiteral("open"), QString()}, {QStringLiteral("wallets"), QJsonArray()}}));
        return;
    }
    auto &b = modules().phi_monero_wallet_backend;
    publishReserves(parse(b.wallet_status()), parse(b.list_wallets()), network);
}

void ZxmrUiBackend::unlockReserve(QString wallet, QString network)
{
    if (wallet.isEmpty()) return;
    ask(kUnlock, QJsonObject{{QStringLiteral("wallet"), wallet}},
        [this, network](bool, const QJsonObject &, const QString &) { listReserveWallets(network); });
}

void ZxmrUiBackend::openVault(QString orderJson)
{
    if (vaultBusy()) return;
    zxmrvault::Order order;
    const QString why = zxmrvault::readOrder(orderJson, &order);
    if (!why.isEmpty()) {
        m_vault = {};
        publishVault(QStringLiteral("unlock"), QStringLiteral("failed"), why);
        return;
    }
    m_vault = order;
    ++m_vaultFlow;
    if (!isContextReady()) {
        publishVault(QStringLiteral("unlock"), QStringLiteral("failed"), QStringLiteral("zXMR's backend is not connected yet: try again"));
        return;
    }
    auto &b = modules().phi_monero_wallet_backend;
    const QJsonObject status = parse(b.wallet_status());
    if (zxmrvault::openProblem(status, order.wallet, order.network).isEmpty()) {
        checkReserve();
        return;
    }
    // Not open: the wallet app asks for its password, in its own sheet.
    const QJsonObject wallets = parse(b.list_wallets());
    bool known = false;
    for (const QJsonValue &v : wallets.value(QStringLiteral("wallets")).toArray()) {
        const QJsonObject w = v.toObject();
        known = known || (w.value(QStringLiteral("name")).toString() == order.wallet
                          && w.value(QStringLiteral("network")).toString() == order.network
                          && !w.value(QStringLiteral("viewOnly")).toBool());
    }
    if (!known) {
        publishVault(QStringLiteral("unlock"), QStringLiteral("needs_wallet"),
                     QStringLiteral("no %1 wallet named %2 that can spend in the Monero wallet app").arg(order.network, order.wallet));
        return;
    }
    publishVault(QStringLiteral("unlock"), QStringLiteral("waiting"));
    const quint64 flow = m_vaultFlow;
    ask(kUnlock, QJsonObject{{QStringLiteral("wallet"), order.wallet}},
        [this, flow](bool ok, const QJsonObject &, const QString &error) {
            if (flow != m_vaultFlow) return;
            if (!ok) {
                publishVault(QStringLiteral("unlock"),
                             error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"), error);
                return;
            }
            const QString problem = zxmrvault::openProblem(parse(modules().phi_monero_wallet_backend.wallet_status()),
                                                          m_vault.wallet, m_vault.network);
            if (!problem.isEmpty()) {
                publishVault(QStringLiteral("unlock"), QStringLiteral("failed"), problem);
                return;
            }
            checkReserve();
        });
}

void ZxmrUiBackend::checkReserve()
{
    auto &b = modules().phi_monero_wallet_backend;
    const QJsonObject status = parse(b.wallet_status());
    const QString primary = zxmrvault::primaryAddress(parse(b.list_wallets()), status, parse(b.receive_info(0)), m_vault.wallet);
    // The reserve must be the wallet's primary address: a subaddress is refused by the program, and
    // an address of another wallet could not be signed for.
    if (primary.isEmpty() || primary != m_vault.reserve) {
        publishVault(QStringLiteral("grant"), QStringLiteral("failed"),
                     primary.isEmpty() ? QStringLiteral("the wallet's primary address is not known")
                                       : QStringLiteral("%1's primary address is not the reserve chosen").arg(m_vault.wallet));
        return;
    }
    const auto grant = zxmrvault::grantOn(parse(b.automation_status()), kZxmrModule, m_vault.wallet);
    switch (grant.kind) {
    case zxmrvault::GrantCheck::Open:
        registerNow();
        return;
    case zxmrvault::GrantCheck::Unavailable:
        publishVault(QStringLiteral("grant"), QStringLiteral("failed"), grant.why);
        return;
    case zxmrvault::GrantCheck::NotOpen:
    case zxmrvault::GrantCheck::None:
        // Nothing was signed or sent: grant it in the wallet app (the view offers it), then open again.
        publishVault(QStringLiteral("grant"), QStringLiteral("needs_grant"), grant.why);
        return;
    }
}

void ZxmrUiBackend::registerNow()
{
    publishVault(QStringLiteral("sign"), QStringLiteral("working"));
    const quint64 flow = m_vaultFlow;
    // Kept for when zxmr_module stops answering: that reply does not say how far the job was.
    const auto sent = std::make_shared<bool>(false);
    // register_vault is a job, followed as prove_deposit is (proveNow).
    followJob(
        [this, v = m_vault](JobReply reply) {
            // The wallet password stays empty: zxmr_module signs through the grant.
            modules().zxmr_module.register_vaultAsyncResult(v.market, v.index, v.reserve, v.collateral,
                                                            zxmrvault::termsJson(v), QString(),
                [reply](logos::AsyncResult<QString> r) { reply(r.ok(), zxmrvault::decodeReply(r.value)); },
                Timeout(zxmrjob::kStartMs));
        },
        [this, flow] { return flow == m_vaultFlow; },
        [this, sent](const QString &note, bool sending) {
            *sent = sending;
            publishVault(sending ? QStringLiteral("send") : QStringLiteral("sign"), QStringLiteral("working"), QString(), note);
        },
        [this, sent](bool answered, const QJsonObject &r) {
            const auto done = zxmrvault::afterRegister(answered, r);
            if (done.ok) publishVault(QStringLiteral("done"), QStringLiteral("ok"), QString(), r.value(QStringLiteral("sent")).toString());
            else publishVault(done.sending || *sent ? QStringLiteral("send") : QStringLiteral("sign"), QStringLiteral("failed"), done.error,
                              QString(), done.refusal, done.unsure);
        });
}

// ── Following a background job ───────────────────────────────────────────

void ZxmrUiBackend::followJob(const JobStart &start, const JobCurrent &current, const JobNote &note, const JobReply &done)
{
    // Deferred: a callback runs on the IPC read stack and must not call out synchronously.
    start([this, current, note, done](bool answered, const QJsonObject &reply) {
        QTimer::singleShot(0, this, [this, current, note, done, answered, reply] {
            if (!current()) return;
            const zxmrjob::Start s = zxmrjob::afterStart(answered, reply);
            if (s.kind == zxmrjob::Start::Ended) {
                done(s.answered, s.reply);
                return;
            }
            note(s.text, false);
            pollJob(s.job, 0, current, note, done);
        });
    });
}

void ZxmrUiBackend::pollJob(qulonglong job, int failedPolls, const JobCurrent &current, const JobNote &note,
                            const JobReply &done)
{
    QTimer::singleShot(zxmrjob::kPollEveryMs, this, [this, job, failedPolls, current, note, done] {
        if (!current()) return;
        modules().zxmr_module.job_statusAsyncResult(job,
            [this, job, failedPolls, current, note, done](logos::AsyncResult<QString> r) {
                const bool answered = r.ok();
                const QJsonObject reply = zxmrvault::decodeReply(r.value);
                QTimer::singleShot(0, this, [this, job, failedPolls, current, note, done, answered, reply] {
                    if (!current()) return;
                    const zxmrjob::Poll p = zxmrjob::afterPoll(answered, reply, failedPolls);
                    if (p.kind == zxmrjob::Poll::Continue) {
                        if (!p.text.isEmpty()) note(p.text, p.sending);
                        pollJob(job, p.failedPolls, current, note, done);
                    } else {
                        done(true, p.reply);
                    }
                });
            },
            Timeout(zxmrjob::kPollTimeoutMs));
    });
}

void ZxmrUiBackend::readReserveBalance(QString wallet)
{
    if (!isContextReady() || wallet.isEmpty()) return;
    auto &b = modules().phi_monero_wallet_backend;
    const QJsonObject status = parse(b.wallet_status());
    const bool open = zxmrvault::openProblem(status, wallet, status.value(QStringLiteral("network")).toString()).isEmpty();
    setReserveBalanceJson(compact(zxmrvault::reserveBalance(status, open ? parse(b.balances(0)) : QJsonObject(), wallet)));
}

void ZxmrUiBackend::dismissVault()
{
    if (vaultBusy()) return;
    ++m_vaultFlow;
    m_vaultState.clear();
    setVaultJson(QString());
}

// ── The view's calls to the core modules ─────────────────────────────────

void ZxmrUiBackend::answerLater(const QString &callId, const QString &payload)
{
    m_reads.finish(callId, payload, now());
    publishReading();
    QTimer::singleShot(0, this, [this, callId, payload] { emit answered(callId, payload); });
}

void ZxmrUiBackend::callModule(QString callId, QString module, QString method, QString argsJson, int timeoutMs)
{
    const zxmrrelay::Call call = zxmrrelay::read(module, method, argsJson);
    if (!call.error.isEmpty()) {
        answerLater(callId, zxmrrelay::refusal(call.error));
        return;
    }
    if (!isContextReady()) {
        answerLater(callId, zxmrrelay::refusal(QStringLiteral("zXMR's backend is not connected yet: try again")));
        return;
    }
    const QString name = module + QLatin1Char('.') + method;
    // The module's own JSON goes back as it is: the view unwraps { ok, result | error }.
    auto done = [this, callId, name](logos::AsyncResult<QString> reply) {
        QString payload = reply.value;
        if (!reply.ok())
            payload = zxmrrelay::refusal(zxmrread::noAnswer(name, QString::fromStdString(reply.error.code),
                                                            QString::fromStdString(reply.error.message)));
        else if (payload.isEmpty())
            payload = zxmrrelay::refusal(QStringLiteral("%1 gave no answer").arg(name));
        answerLater(callId, payload);
    };
    const Timeout timeout(timeoutMs > 0 ? timeoutMs : kRelayUnboundedMs);
    m_reads.begin(callId, zxmrread::Read{module, method, argsJson}, now());
    publishReading();
    if (m_reads.reading() && !(m_tick && m_tick->isActive())) {
        if (!m_tick) {
            m_tick = new QTimer(this);
            m_tick->setInterval(1000);
            connect(m_tick, &QTimer::timeout, this, [this] { tickReading(); });
        }
        m_tick->start();
    }
    const QVariantList &a = call.args;
    auto text = [&a](int i) { return a.at(i).toString(); };
    auto count = [&a](int i) { return a.at(i).toULongLong(); };

    // One typed call per pair of the allow-list: the SDK has no generic call.
    if (module == QStringLiteral("zxmr_module")) {
        auto &z = modules().zxmr_module;
        if (method == QStringLiteral("get_config")) return z.get_configAsyncResult(done, timeout);
        if (method == QStringLiteral("state")) return z.stateAsyncResult(done, timeout);
        if (method == QStringLiteral("records")) return z.recordsAsyncResult(done, timeout);
        if (method == QStringLiteral("token")) return z.tokenAsyncResult(count(0), text(1), done, timeout);
        if (method == QStringLiteral("collateral"))
            return z.collateralAsyncResult(count(0), count(1), text(2), done, timeout);
        if (method == QStringLiteral("wallet_automation")) return z.wallet_automationAsyncResult(done, timeout);
        if (method == QStringLiteral("verification")) return z.verificationAsyncResult(done, timeout);
        if (method == QStringLiteral("configure")) return z.configureAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("submit")) return z.submitAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("job_status")) return z.job_statusAsyncResult(count(0), done, timeout);
        if (method == QStringLiteral("attestation_choice"))
            return z.attestation_choiceAsyncResult(text(0), text(1), text(2), done, timeout);
        if (method == QStringLiteral("reserve_message")) return z.reserve_messageAsyncResult(count(0), done, timeout);
        if (method == QStringLiteral("register_deposit_key_image"))
            return z.register_deposit_key_imageAsyncResult(count(0), text(1), done, timeout);
        // Proving a redemption's payment: (vault, txid, payments, tx key, wallet password).
        if (method == QStringLiteral("justify_spend"))
            return z.justify_spendAsyncResult(count(0), text(1), text(2), text(3), text(4), done, timeout);
        if (method == QStringLiteral("deploy_status")) return z.deploy_statusAsyncResult(done, timeout);
        if (method == QStringLiteral("deploy")) return z.deployAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("initialize")) return z.initializeAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("create_token")) return z.create_tokenAsyncResult(count(0), done, timeout);
        if (method == QStringLiteral("prove_deposit"))
            return z.prove_depositAsyncResult(count(0), text(1), text(2), text(3), text(4), done, timeout);
        // The curator's logic (relay_logic.cpp, curateCalls).
        if (method == QStringLiteral("curate_meta")) return z.curate_metaAsyncResult(done, timeout);
        if (method == QStringLiteral("curate_view")) return z.curate_viewAsyncResult(count(0), text(1), done, timeout);
        if (method == QStringLiteral("curate_plan"))
            return z.curate_planAsyncResult(text(0), count(1), text(2), text(3), done, timeout);
        if (method == QStringLiteral("curate_wizard")) return z.curate_wizardAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("address_of")) return z.address_ofAsyncResult(text(0), text(1), done, timeout);
        // The account of each role (relay_logic.cpp, roleCalls).
        if (method == QStringLiteral("role_accounts")) return z.role_accountsAsyncResult(done, timeout);
        if (method == QStringLiteral("account_change")) return z.account_changeAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("choose_account")) return z.choose_accountAsyncResult(text(0), text(1), text(2), done, timeout);
        // The operator's logic (relay_logic.cpp, operateCalls).
        if (method == QStringLiteral("operate_view")) return z.operate_viewAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("use_view")) return z.use_viewAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("overview")) return z.overviewAsyncResult(text(0), done, timeout);
        // Relay · Headers' logic (relay_logic.cpp, headersCalls).
        if (method == QStringLiteral("headers_view")) return z.headers_viewAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("headers_times"))
            return z.headers_timesAsyncResult(count(0), text(1), done, timeout);
        if (method == QStringLiteral("headers_push_text"))
            return z.headers_push_textAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("headers_answers")) return z.headers_answersAsyncResult(text(0), done, timeout);
        // Relay · Headers' "Try the protocol" (relay_logic.cpp, forgeCalls).
        if (method == QStringLiteral("forge_status")) return z.forge_statusAsyncResult(done, timeout);
        if (method == QStringLiteral("forge_header")) return z.forge_headerAsyncResult(done, timeout);
        // What a transaction costs, and finalizing by hand (relay_logic.cpp, spendCalls).
        if (method == QStringLiteral("spend_estimate")) return z.spend_estimateAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("deploy_plan")) return z.deploy_planAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("finalize_ready")) return z.finalize_readyAsyncResult(done, timeout);
        if (method == QStringLiteral("finalize_headers")) return z.finalize_headersAsyncResult(done, timeout);
        // The testnet price oracle (relay_logic.cpp, oracleCalls).
        if (method == QStringLiteral("oracle_status")) return z.oracle_statusAsyncResult(done, timeout);
        if (method == QStringLiteral("token_info")) return z.token_infoAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("feed_check")) return z.feed_checkAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("feed_create")) return z.feed_createAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("feed_post")) return z.feed_postAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("oracle_keep_fresh"))
            return z.oracle_keep_freshAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("oracle_stop_keeping"))
            return z.oracle_stop_keepingAsyncResult(text(0), done, timeout);
    } else if (module == QStringLiteral("monero_attestation_module")) {
        auto &m = modules().monero_attestation_module;
        if (method == QStringLiteral("get_config")) return m.get_configAsyncResult(done, timeout);
        if (method == QStringLiteral("attestation")) return m.attestationAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("suspicious_headers")) return m.suspicious_headersAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("evidence")) return m.evidenceAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("disputes")) return m.disputesAsyncResult(done, timeout);
        if (method == QStringLiteral("configure")) return m.configureAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("challenge")) return m.challengeAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("awaiting")) return m.awaitingAsyncResult(done, timeout);
        if (method == QStringLiteral("respond")) return m.respondAsyncResult(text(0), text(1), text(2), done, timeout);
        if (method == QStringLiteral("set_auto_defend")) return m.set_auto_defendAsyncResult(a.at(0).toBool(), done, timeout);
        if (method == QStringLiteral("place")) return m.placeAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("initialize")) return m.initializeAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("headers"))
            return m.headersAsyncResult(text(0), count(1), count(2), done, timeout);
        if (method == QStringLiteral("push_headers")) return m.push_headersAsyncResult(count(0), done, timeout);
        if (method == QStringLiteral("push_status")) return m.push_statusAsyncResult(done, timeout);
        if (method == QStringLiteral("push_cancel")) return m.push_cancelAsyncResult(done, timeout);
        if (method == QStringLiteral("relayer")) return m.relayerAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("stake")) return m.stakeAsyncResult(done, timeout);
        if (method == QStringLiteral("unstake")) return m.unstakeAsyncResult(done, timeout);
        if (method == QStringLiteral("withdraw")) return m.withdrawAsyncResult(done, timeout);
    } else if (module == QStringLiteral("monero_node_module")) {
        auto &n = modules().monero_node_module;
        if (method == QStringLiteral("get_node_config")) return n.get_node_configAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("set_node_config")) return n.set_node_configAsyncResult(text(0), text(1), done, timeout);
        if (method == QStringLiteral("get_info")) return n.get_infoAsyncResult(text(0), done, timeout);
        if (method == QStringLiteral("raw_json_rpc"))
            return n.raw_json_rpcAsyncResult(text(0), text(1), text(2), done, timeout);
    }
    // lez_core answers raw values, not zxmr_module's JSON: the view gets them as `{ ok, result }`.
    if (module == QStringLiteral("lez_core")) {
        auto &l = modules().lez_core;
        if (method == QStringLiteral("list_accounts")) {
            return l.list_accountsAsyncResult(
                [this, callId, name](logos::AsyncResult<QVariantList> reply) {
                    if (!reply.ok()) {
                        answerLater(callId, zxmrrelay::refusal(zxmrread::noAnswer(name, QString::fromStdString(reply.error.code), QString())));
                        return;
                    }
                    answerLater(callId, QString::fromUtf8(QJsonDocument(QJsonObject{{QStringLiteral("ok"), true},
                                                                                    {QStringLiteral("result"), QJsonArray::fromVariantList(reply.value)}})
                                                              .toJson(QJsonDocument::Compact)));
                },
                timeout);
        }
        // The names the person gave the account in the LEZ App; none is an empty list, not a failure.
        if (method == QStringLiteral("get_all_labels_for_account")) {
            return l.get_all_labels_for_accountAsyncResult(
                text(0), a.at(1).toBool(),
                [this, callId, name](logos::AsyncResult<QStringList> reply) {
                    if (!reply.ok()) {
                        answerLater(callId, zxmrrelay::refusal(zxmrread::noAnswer(name, QString::fromStdString(reply.error.code), QString())));
                        return;
                    }
                    answerLater(callId, QString::fromUtf8(QJsonDocument(QJsonObject{{QStringLiteral("ok"), true},
                                                                                    {QStringLiteral("result"), QJsonArray::fromStringList(reply.value)}})
                                                              .toJson(QJsonDocument::Compact)));
                },
                timeout);
        }
        if (method == QStringLiteral("get_balance")) {
            return l.get_balanceAsyncResult(
                text(0), a.at(1).toBool(),
                [this, callId, name](logos::AsyncResult<QString> reply) {
                    if (!reply.ok()) {
                        answerLater(callId, zxmrrelay::refusal(zxmrread::noAnswer(name, QString::fromStdString(reply.error.code), QString())));
                        return;
                    }
                    // An empty answer is what lez_core gives for a failed read.
                    if (reply.value.trimmed().isEmpty()) {
                        answerLater(callId, zxmrrelay::refusal(QStringLiteral("%1 gave no balance").arg(name)));
                        return;
                    }
                    answerLater(callId, QString::fromUtf8(QJsonDocument(QJsonObject{{QStringLiteral("ok"), true},
                                                                                    {QStringLiteral("result"), reply.value.trimmed()}})
                                                              .toJson(QJsonDocument::Compact)));
                },
                timeout);
        }
    }
    // On the allow-list but not dispatched above: a pair added to one and not the other.
    answerLater(callId, zxmrrelay::refusal(QStringLiteral("%1 is allowed but not relayed").arg(name)));
}

// ── What is being read ───────────────────────────────────────────────────

qint64 ZxmrUiBackend::now()
{
    if (!m_clock.isValid()) m_clock.start();
    return m_clock.elapsed();
}

// A line that goes idle for a moment between two reads of one refresh would flicker: it settles
// kReadingSettleMs after the last read ends, and only then says idle or what failed.
void ZxmrUiBackend::publishReading(bool settled)
{
    if (!m_reads.reading() && !settled) {
        const quint64 seq = ++m_readingSeq;
        QTimer::singleShot(kReadingSettleMs, this, [this, seq] {
            if (seq == m_readingSeq && !m_reads.reading()) publishReading(true);
        });
        return;
    }
    ++m_readingSeq;
    if (settled) {
        if (const auto ms = m_reads.settled()) readAgainIn(*ms);
        else if (m_retry) m_retry->stop();
    }
    const QString json = compact(m_reads.status(now()));
    if (json == m_reading) return;
    m_reading = json;
    setReadingJson(json);
    if (!m_reads.reading() && m_tick) m_tick->stop();
}

void ZxmrUiBackend::readAgainIn(int ms)
{
    if (!m_retry) {
        m_retry = new QTimer(this);
        m_retry->setSingleShot(true);
        connect(m_retry, &QTimer::timeout, this, [this] {
            // Something is being read: this is set again once that has settled.
            if (m_reads.reading()) return;
            emit readAgain(m_reads.readingAgain());
        });
    }
    // Other reads settle meanwhile (the balances, every 15 s): they do not put it off.
    if (!m_retry->isActive()) m_retry->start(ms);
}

void ZxmrUiBackend::tickReading()
{
    if (!m_reads.reading()) {
        publishReading(true);
        return;
    }
    if (m_reads.oldestMs(now()) >= zxmrread::kSyncAfterMs) askSync();
    publishReading();
}

// A read that takes long may wait on the wallet catching up: ask lez_core where it is.
void ZxmrUiBackend::askSync()
{
    // get_current_block_height asks the sequencer: not every second.
    if (m_syncAsking || !isContextReady() || (m_syncAt > 0 && now() - m_syncAt < kLezWatchMs)) return;
    m_syncAsking = true;
    m_syncAt = now();
    modules().lez_core.get_last_synced_blockAsyncResult(
        [this](logos::AsyncResult<qint64> last) {
            const qint64 synced = last.ok() ? last.value : 0;
            modules().lez_core.get_current_block_heightAsyncResult(
                [this, synced](logos::AsyncResult<qint64> current) {
                    m_syncAsking = false;
                    m_reads.setSync(synced, current.ok() ? current.value : 0);
                    publishReading();
                },
                Timeout(kLezProbeMs));
        },
        Timeout(kLezProbeMs));
}

// ── The LEZ App ───────────────────────────────────────────────────

void ZxmrUiBackend::openLezWallet()
{
    setOpenLezJson(compact(zxmropen::asking()));
    ask(zxmropen::intent(), zxmropen::params(), [this](bool ok, const QJsonObject &, const QString &error) {
        setOpenLezJson(compact(zxmropen::answered(ok, error)));
    });
}

void ZxmrUiBackend::watchLezWallet(bool on)
{
    if (!on) {
        if (m_watch) m_watch->stop();
        return;
    }
    if (!m_watch) {
        m_watch = new QTimer(this);
        m_watch->setInterval(kLezWatchMs);
        connect(m_watch, &QTimer::timeout, this, [this] { probeLezWallet(); });
    }
    m_watch->start();
    probeLezWallet();
}

// What the top of `role`'s page asks next: decided from the facts the page read (setup_logic.h), kept per role.
// Only a known role is answered, and only from a JSON object; nothing here reads LEZ or signs.
void ZxmrUiBackend::describeSetup(QString role, QString factsJson)
{
    static const QStringList roles{QStringLiteral("curator"), QStringLiteral("operator"), QStringLiteral("oracle"),
                                   QStringLiteral("user"), QStringLiteral("relayer")};
    if (!roles.contains(role)) return;
    const QJsonDocument doc = QJsonDocument::fromJson(factsJson.toUtf8());
    if (!doc.isObject()) return;
    QJsonObject facts = doc.object();
    facts.insert(QStringLiteral("role"), role);
    m_setup.insert(role, zxmrsetup::describe(facts));
    setSetupJson(compact(m_setup));
}

// list_accounts answers an empty list while the wallet is locked. The reply only reads: nothing
// here opens the wallet or hands lez_core a password.
void ZxmrUiBackend::probeLezWallet()
{
    if (!isContextReady()) return;
    modules().lez_core.list_accountsAsyncResult(
        [this](logos::AsyncResult<QVariantList> reply) { setLezWalletOpen(reply.ok() && zxmropen::walletOpen(reply.value)); },
        Timeout(kLezProbeMs));
}
