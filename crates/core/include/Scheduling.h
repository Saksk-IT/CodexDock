#pragma once
#include <stdbool.h>
#include <stdint.h>

enum { CDRefresh = 0, CDTest = 1, CDWake = 2, CDRedeem = 3, CDLogin = 4, CDOther = 5 };
typedef struct { uint8_t kind; uintptr_t active; } CDSlot;
typedef struct {
    uint8_t kind;
    bool duplicate, reserved, archived, authorized, observed;
} CDOffer;
bool cd_accept_task(CDOffer offer);
uintptr_t cd_next_task(const CDSlot *slots, uintptr_t count);
typedef struct {
    double interval, completed, postponed, retry;
    bool failed, automatic_retry;
} CDRefreshSchedule;
bool cd_refresh_due(CDRefreshSchedule schedule, double now);
uint32_t cd_next_failure(uint32_t previous);
