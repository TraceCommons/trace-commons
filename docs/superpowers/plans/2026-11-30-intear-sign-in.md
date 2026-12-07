# Intear Sign-In Implementation Plan

> **For agentic workers:** Use superpowers:executing-plans to implement this plan.

**Goal:** Offer Intear in the Near.ai browser wallet selector.

**Design:** Use NEAR Connect for wallet selection and the official Intear web popup for one-shot signing. Use an ephemeral Web Crypto key to authenticate the connection, request a NEP-413 signature in the same operation, and submit the result through the existing daemon verifier.

## Constraints

The app must keep the connection key in memory, omit function-call key and transaction requests, and keep the browser's existing content security policy. No new external code dependency is required.

## Implementation

- [x] Exercise Intear selection through the real browser controller with a simulated wallet popup. Verify exact origin and window checks, the signed challenge payload, and the absence of a storage write.
- [x] Add the built-in Intear entry and popup handshake. Bind the popup to the current ceremony and close it on success, cancel, expiry, or disposal.
- [x] Run the wallet browser and focused native verification suites, and exercise the popup with a real browser and synthetic wallet response.
- [ ] Qualify a real wallet login on staging before release.
