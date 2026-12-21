#pragma once
#include <stdbool.h>
#include <stdint.h>

// Quota ABI. Missing observations are NaN, never zero or "100%".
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

uint8_t cd_default_parallel(void);
uint8_t cd_parallel(uint8_t requested);
bool cd_can_start(uintptr_t busy, uintptr_t limit, bool directory_busy);
// Replaces project numbers with source row indices, in dispatch order.
void cd_recovery_order(uintptr_t *projects, uintptr_t count);

// Borrowed UTF-8 for fixed labels. Never free the bytes.
typedef struct { const uint8_t *bytes; uintptr_t length; } CDStaticText;
CDStaticText cd_default_prompt(void);
CDStaticText cd_journal_category(const uint8_t *utf8, uintptr_t length);
bool cd_known_reason(const uint8_t *utf8, uintptr_t length);
uintptr_t cd_prompt_limit(void);
bool cd_model_allowed(const uint8_t *utf8, uintptr_t length);
bool cd_record_mark(bool previous, bool flagged, bool explicit_mark);

typedef struct { uintptr_t offset, length; bool html, found; } CDDrawingRange;
CDDrawingRange cd_drawing(const uint8_t *utf8, uintptr_t length);

#include "Scheduling.h"

bool cd_low_alert(CDLimits, double percent);
#include "Workflows.h"
