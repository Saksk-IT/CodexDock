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
