#pragma once
#include <stdbool.h>
#include <stdint.h>

// By-value ABI. Missing observations are NaN, never zero or "100%".
typedef struct {
    double short_left, week_left, short_reset, week_reset;
    bool blocked;
} CDLimits;
typedef struct { double hourly, weekly; } CDThresholds;
typedef enum {
    CDReady, CDUnknown, CDStale, CDBelow, CDFlagged, CDVerify, CDExhausted, CDBlocked
} CDFit;

CDThresholds cd_thresholds(void);
CDFit cd_classify(CDLimits, CDThresholds, double now, double updated, bool flagged, bool warning);
bool cd_precedes(CDLimits left, CDLimits right);
bool cd_fresh(double now, double updated, double skew);
bool cd_current(CDLimits, double now);
bool cd_depleted(CDLimits, CDThresholds);
double cd_score(CDLimits, CDThresholds, double now);
bool cd_can_wake(CDLimits, bool flagged, double now);
uint32_t cd_retry_seconds(uint32_t failures);
