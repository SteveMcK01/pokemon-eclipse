#ifndef ECLIPSE_FREESTANDING_MATH_H
#define ECLIPSE_FREESTANDING_MATH_H
static inline float sqrtf(float x) { return __builtin_sqrtf(x); }
static inline double sqrt(double x) { return __builtin_sqrt(x); }
static inline float fabsf(float x) { return __builtin_fabsf(x); }
static inline double fabs(double x) { return __builtin_fabs(x); }
#endif
