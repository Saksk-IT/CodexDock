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

typedef enum {
    CDSessionUnknown, CDSessionWaiting, CDSessionRunning,
    CDSessionError, CDSessionIdle, CDSessionUnloaded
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
