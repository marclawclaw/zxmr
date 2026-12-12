#include "zxmr_ui_backend.h"

#include "logos_sdk.h"
#include "pay_logic.h"

#include <QJsonArray>
#include <QJsonDocument>
#include <QTimer>

namespace {

const QString kIntents = QStringLiteral("intents_module");
const QString kUnlock = QStringLiteral("monero.wallet.unlock");
const QString kManage = QStringLiteral("monero.accounts.manage");
const QString kReview = QStringLiteral("monero.wallet.review_send");
const QString kTxKey = QStringLiteral("monero.wallet.tx_key");
const QString kReceive = QStringLiteral("monero.wallet.receive_address");

// intents_module answers request/result at once; the person's answer comes with `settled`.
constexpr int kIntentsCallMs = 10000;
// zxmr_module's prove_deposit builds the evidence and waits for the transaction's block.
constexpr int kProveMs = 600000;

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

void ZxmrUiBackend::ask(const QString &intent, const QJsonObject &params, Answer answer)
{
    if (!isContextReady()) {
        answer(false, {}, QStringLiteral("unavailable"));
        return;
    }
    modules().bind_intents(kIntents).requestAsyncResult(intent, compact(params),
        [this, answer](logos::AsyncResult<QString> reply) {
            const QJsonObject r = parse(reply.value);
            QTimer::singleShot(0, this, [this, answer, r, ok = reply.ok()] {
                if (!ok || !r.value(QStringLiteral("ok")).toBool()) {
                    // not_declared, or failed when over intents_module's rate.
                    answer(false, {}, ok ? errorOf(r, QStringLiteral("failed")) : QStringLiteral("unavailable"));
                    return;
                }
                const QString handle = r.value(QStringLiteral("handle")).toString();
                m_asks[handle] = Pending{r.value(QStringLiteral("receipt")).toString(), answer};
                fetchResult(handle);  // it may have settled before this reply
            });
        },
        Timeout(kIntentsCallMs));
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
                m_asks.erase(it);
                const QJsonObject result = r.value(QStringLiteral("result")).toObject();
                answer(result.value(QStringLiteral("ok")).toBool(), result.value(QStringLiteral("data")).toObject(),
                       result.value(QStringLiteral("error")).toString());
            });
        },
        Timeout(kIntentsCallMs));
}

// ── Paying a deposit ─────────────────────────────────────────────────────

bool ZxmrUiBackend::readOrder(const QString &orderJson)
{
    const QJsonObject o = parse(orderJson);
    Order order;
    order.deposit = static_cast<qulonglong>(o.value(QStringLiteral("deposit")).toDouble(-1));
    order.reserve = o.value(QStringLiteral("reserve")).toString();
    order.amount = o.value(QStringLiteral("amount")).toString();
    order.network = o.value(QStringLiteral("network")).toString();
    order.wallet = o.value(QStringLiteral("wallet")).toString();
    if (o.value(QStringLiteral("deposit")).toDouble(-1) < 0 || order.reserve.isEmpty() || order.network.isEmpty()
        || zxmrpay::xmrOf(order.amount).isEmpty())
        return false;
    m_order = order;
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
        {QStringLiteral("step"), step},
        {QStringLiteral("state"), state},
        {QStringLiteral("wallet"), m_order.wallet},
        {QStringLiteral("requestId"), m_requestId},
        {QStringLiteral("txid"), m_txid},
        {QStringLiteral("error"), error},
        {QStringLiteral("keyHeld"), !m_txKey.isEmpty()},
    }));
}

void ZxmrUiBackend::payDeposit(QString orderJson)
{
    if (busy()) return;
    if (!readOrder(orderJson)) {
        publish(QStringLiteral("unlock"), QStringLiteral("failed"), QStringLiteral("bad order"));
        return;
    }
    ++m_flow;
    m_requestId.clear();
    m_txid.clear();
    m_txKey.clear();
    unlockThenPrepare();
}

void ZxmrUiBackend::unlockThenPrepare()
{
    auto &b = modules().monero_wallet_backend;
    const QJsonObject status = parse(b.wallet_status());
    QJsonObject wallets;
    const QString state = status.value(QStringLiteral("state")).toString();
    if (state != QStringLiteral("ready") && state != QStringLiteral("syncing")) wallets = parse(b.list_wallets());
    const auto choice = zxmrpay::chooseWallet(status, wallets, m_order.network, m_order.wallet);
    switch (choice.kind) {
    case zxmrpay::WalletChoice::Ready:
        m_order.wallet = choice.wallet;
        prepareSend();
        return;
    case zxmrpay::WalletChoice::WrongNetwork:
        m_order.wallet = choice.wallet;
        publish(QStringLiteral("unlock"), QStringLiteral("failed"), choice.why);
        return;
    case zxmrpay::WalletChoice::Unavailable:
        publish(QStringLiteral("unlock"), QStringLiteral("failed"),
                QStringLiteral("the Monero wallet did not answer (%1): is the Monero wallet app installed?").arg(choice.why));
        return;
    case zxmrpay::WalletChoice::Manage:
        // monero.accounts.manage answers on arrival, not once a wallet is open: the person opens
        // one there, then pays again.
        publish(QStringLiteral("unlock"), QStringLiteral("needs_wallet"), choice.why);
        ask(kManage, {}, [](bool, const QJsonObject &, const QString &) {});
        return;
    case zxmrpay::WalletChoice::Unlock:
        break;
    }
    m_order.wallet = choice.wallet;
    publish(QStringLiteral("unlock"), QStringLiteral("waiting"));
    const quint64 flow = m_flow;
    ask(kUnlock, QJsonObject{{QStringLiteral("wallet"), choice.wallet}},
        [this, flow](bool ok, const QJsonObject &, const QString &error) {
            if (flow != m_flow) return;
            if (!ok) {
                publish(QStringLiteral("unlock"),
                        error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"), error);
                return;
            }
            const QJsonObject st = parse(modules().monero_wallet_backend.wallet_status());
            const QString s = st.value(QStringLiteral("state")).toString();
            if (s != QStringLiteral("ready") && s != QStringLiteral("syncing")) {
                publish(QStringLiteral("unlock"), QStringLiteral("failed"), QStringLiteral("the wallet did not open"));
                return;
            }
            prepareSend();
        });
}

void ZxmrUiBackend::prepareSend()
{
    publish(QStringLiteral("prepare"), QStringLiteral("working"));
    const QJsonObject r = parse(modules().monero_wallet_backend.prepare_send(compact(QJsonObject{
        {QStringLiteral("address"), m_order.reserve},
        {QStringLiteral("amount"), m_order.amount},
    })));
    if (!r.value(QStringLiteral("ok")).toBool()) {
        // Nothing was prepared, so nothing can have been sent.
        const QString why = r.value(QStringLiteral("code")).toString() == QStringLiteral("waiting_for_tor")
                                ? QStringLiteral("the wallet is moving to Tor: pay again in a moment")
                                : errorOf(r, QStringLiteral("monero_wallet_backend did not answer"));
        publish(QStringLiteral("prepare"), QStringLiteral("failed"), why);
        return;
    }
    m_requestId = r.value(QStringLiteral("requestId")).toString();
    // Right away: a preview expires 120 s after it is built.
    publish(QStringLiteral("review"), QStringLiteral("waiting"));
    const quint64 flow = m_flow;
    ask(kReview, QJsonObject{{QStringLiteral("requestId"), m_requestId},
                             {QStringLiteral("exactAmount"), zxmrpay::xmrOf(m_order.amount)}},
        [this, flow](bool ok, const QJsonObject &data, const QString &error) {
            if (flow == m_flow) reviewed(ok, data, error);
        });
}

void ZxmrUiBackend::reviewed(bool ok, const QJsonObject &data, const QString &error)
{
    // On a refusal, what the send itself says: failed is no proof nothing was sent.
    const QJsonObject status = ok ? QJsonObject{} : parse(modules().monero_wallet_backend.send_status(m_requestId));
    const auto outcome = zxmrpay::afterReview(ok, data.value(QStringLiteral("txids")), error, status);
    if (outcome.cancel) modules().monero_wallet_backend.cancel_send(m_requestId);
    switch (outcome.kind) {
    case zxmrpay::ReviewOutcome::Sent:
        m_txid = outcome.txid;
        askKey();
        return;
    case zxmrpay::ReviewOutcome::NotSent:
        publish(QStringLiteral("review"),
                error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"), outcome.why);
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

void ZxmrUiBackend::proveTxid(QString orderJson, QString txid)
{
    if (busy()) return;
    const QString t = zxmrpay::txidOf(txid);
    if (!readOrder(orderJson) || t.isEmpty()) {
        publish(QStringLiteral("txkey"), QStringLiteral("failed"), QStringLiteral("bad order or transaction id"));
        return;
    }
    ++m_flow;
    m_requestId.clear();
    m_txKey.clear();
    m_txid = t;
    askKey();
}

void ZxmrUiBackend::askTxKey()
{
    if (busy() || m_txid.isEmpty()) return;
    askKey();
}

void ZxmrUiBackend::askKey()
{
    publish(QStringLiteral("txkey"), QStringLiteral("waiting"));
    QJsonObject params{{QStringLiteral("txid"), m_txid}};
    if (!m_order.wallet.isEmpty()) params.insert(QStringLiteral("wallet"), m_order.wallet);
    const quint64 flow = m_flow;
    ask(kTxKey, params, [this, flow](bool ok, const QJsonObject &data, const QString &error) {
        if (flow != m_flow) return;
        const QString key = data.value(QStringLiteral("txKey")).toString();
        if (!ok || !zxmrpay::isTxKey(key) || zxmrpay::txidOf(data.value(QStringLiteral("txid")).toString()) != m_txid) {
            // Paid, not provable yet: the txid is all a second ask needs.
            publish(QStringLiteral("txkey"),
                    error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"),
                    ok ? QStringLiteral("the wallet's answer is not this transaction's key") : error);
            return;
        }
        m_txKey = key;
        proveNow();
    });
}

void ZxmrUiBackend::prove()
{
    if (busy() || m_txid.isEmpty() || m_txKey.isEmpty()) return;
    proveNow();
}

void ZxmrUiBackend::proveNow()
{
    publish(QStringLiteral("prove"), QStringLiteral("working"));
    const quint64 flow = m_flow;
    modules().zxmr_module.prove_depositAsyncResult(m_order.deposit, m_txid, m_order.reserve, m_txKey, QString(),
        [this, flow](logos::AsyncResult<QString> reply) {
            // zxmr_module answers { ok, result | error } as a JSON string, which may arrive
            // encoded once more.
            QJsonObject r = parse(reply.value);
            if (r.isEmpty())
                r = parse(QJsonDocument::fromJson("[" + reply.value.toUtf8() + "]").array().at(0).toString());
            QTimer::singleShot(0, this, [this, flow, r, ok = reply.ok()] {
                if (flow != m_flow) return;
                if (!ok) {
                    publish(QStringLiteral("prove"), QStringLiteral("failed"), QStringLiteral("zxmr_module did not answer"));
                } else if (!r.value(QStringLiteral("ok")).toBool()) {
                    publish(QStringLiteral("prove"), QStringLiteral("failed"), errorOf(r, QStringLiteral("not proven")));
                } else {
                    publish(QStringLiteral("done"), QStringLiteral("ok"));
                }
            });
        },
        Timeout(kProveMs));
}

void ZxmrUiBackend::dismissPay()
{
    if (busy()) return;
    ++m_flow;
    m_requestId.clear();
    m_txid.clear();
    m_txKey.clear();
    m_step.clear();
    m_state.clear();
    setPayJson(QString());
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

void ZxmrUiBackend::manageWallets()
{
    setManageJson(compact(QJsonObject{{QStringLiteral("state"), QStringLiteral("asking")}}));
    ask(kManage, {}, [this](bool ok, const QJsonObject &, const QString &error) {
        setManageJson(compact(QJsonObject{{QStringLiteral("state"), ok ? QStringLiteral("ok") : QStringLiteral("failed")},
                                          {QStringLiteral("error"), error}}));
    });
}
