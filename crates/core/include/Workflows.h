#pragma once
#include <stdbool.h>
#include <stdint.h>

typedef struct {
    bool archived, assigned, busy, authorized, flagged;
} CDAvailability;
typedef enum {
    CDAvailable, CDArchived, CDAssigned, CDBusy, CDUnauthorized, CDQualityBlocked
} CDAccess;
CDAccess cd_access(CDAvailability, bool automatic);

typedef struct {
    bool archived, running, bound, ready, low, pending, failed, favorite, expiring;
} CDCatalogRow;
bool cd_matches(CDCatalogRow, uint8_t filter, uint8_t quality, bool flagged);

typedef struct {
    bool active, excluded, claimed, selected, cancelled, can_pause;
} CDReview;
typedef enum {
    CDSkip, CDResume, CDPause, CDApproval, CDUncertain, CDRunning,
    CDExcluded, CDClaimed, CDActiveExcluded, CDActiveClaimed
} CDDecision;
CDDecision cd_review(CDReview, const uint8_t *state, uintptr_t length);
uint8_t cd_switch_countdown(void);

typedef struct {
    bool authorized, pending, uncertain, original, switched, expected, confirmed, compatible, sufficient;
} CDHandoff;
typedef enum {
    CDHaltRecovery, CDCheckReceipt, CDUpdateBridge, CDPrepareSwitch, CDAskHandoff, CDWaitQuota, CDRecheck
} CDNext;
CDNext cd_handoff(CDHandoff);
typedef enum { CDTurnReady, CDProgressed, CDAlreadyClaimed, CDContextChanged } CDRecheckResult;
CDRecheckResult cd_recheck_turn(bool same_turn, bool same_context, bool eligible, bool claimed);
typedef struct {
    bool same_turn, same_context, permitted, claimed, verified, unrelated;
} CDStoppedTurn;
CDRecheckResult cd_recheck_stopped_turn(CDStoppedTurn, const uint8_t *state, uintptr_t length);
typedef struct {
    bool test, switched, has_intent, abandoned, all_queued, delivery_possible;
} CDQueueHead;
bool cd_can_park_test(CDQueueHead);
uint32_t cd_recovery_delay(const uint8_t *reason, uintptr_t length, uint32_t failures);
uint32_t cd_discovery_delay(const uint8_t *reason, uintptr_t length, uint32_t failures, bool can_park);

typedef enum {
    CDSessionUnknown, CDSessionWaiting, CDSessionRunning,
    CDSessionError, CDSessionIdle, CDSessionUnloaded, CDSessionCompleted
} CDSessionState;
typedef struct { CDSessionState state; bool active; } CDSession;
CDSession cd_session(const uint8_t *status, uintptr_t length, bool waiting);
uintptr_t cd_manual_limit(void);
uintptr_t cd_page_size(void);

typedef enum {
    CDQueuedStep, CDSendingStep, CDSubmittedStep, CDRunningStep, CDWaitingStep, CDTerminalStep,
    CDDoneStep, CDUnknownStep, CDFailedStep, CDStoppedStep
} CDDelivery;
typedef struct {
    bool dispatching, paused, stopping;
    uintptr_t queued, sending, submitted, running, waiting, done, unknown, failed, stopped;
} CDBatchProgress;
CDBatchProgress cd_count_step(CDBatchProgress, CDDelivery);
typedef struct { bool active, cancel, recheck; } CDClosing;
CDClosing cd_close_step(CDDelivery, bool interrupted_after_switch);

typedef struct { uintptr_t pending, replies, failed, cancelled; } CDTestSummary;
CDTestSummary cd_record_result(CDTestSummary, bool reply, bool failed, bool cancelled);
