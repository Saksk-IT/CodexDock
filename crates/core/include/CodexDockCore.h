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
double cd_account_sort_key(double value, bool reset, bool descending, double now);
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
typedef struct { CDStaticText percent, estimate, reset; } CDSkydiveHints;
// will_reset = -1 when unknown. A zero reset timestamp means no fixed date.
CDSkydiveHints cd_skydive_hints(double remaining, bool exhausted, int8_t will_reset);
CDStaticText cd_skydive_status(bool available, int64_t reset, int64_t ends, int64_t now);
typedef struct { uint8_t bytes[64]; uintptr_t length; } CDCardHint;
CDCardHint cd_account_card_hint(double left, double reset, double now, bool wakeable);
bool cd_task_matches(uintptr_t, bool, bool, bool);
bool cd_usage_visible(uintptr_t filter, bool bound);
// Seven daily values per account, negative for missing. Output = total,
// seven chart values and a sorted (source index, amount) pair per account.
bool cd_usage_report(const int64_t *days, uintptr_t n, bool full_week, int64_t *out);
// Seven days, negative for unavailable. Returns -1 for no readings.
int64_t cd_daily_average(const int64_t days[7]);
int32_t cd_usage_share(uint64_t, uint64_t);
CDStaticText cd_workbench_label(uint8_t group, uintptr_t index);
bool cd_instance_matches(uintptr_t, bool, bool, const uint8_t *, uintptr_t, const uint8_t *, uintptr_t);
int32_t cd_week_slot(const uint8_t *, uintptr_t);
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

CDStaticText cd_mac_target(void);
uint64_t cd_mac_max_bytes(void);
bool cd_mac_version(const uint8_t *raw, uintptr_t length);
bool cd_mac_newer(const uint8_t *next, uintptr_t next_len, const uint8_t *current, uintptr_t current_len);
CDStaticText cd_mac_feed_name(void);
uintptr_t cd_manifest_limit(void);
typedef struct { uint8_t version[29], signature[64]; uintptr_t length; } CDMacRelease;
// Zero length for an untrusted feed. The public key is base64 from the installed bundle.
CDMacRelease cd_mac_release(const uint8_t *json, uintptr_t length, const uint8_t *key, uintptr_t key_len);
typedef struct { uint8_t bytes[144]; uintptr_t length; } CDMessage;
CDMessage cd_mac_message(const uint8_t *version, uintptr_t version_len, uint64_t size,
                         const uint8_t *digest, uintptr_t digest_len);
