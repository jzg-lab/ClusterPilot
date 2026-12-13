"""P7. Require consecutive two-sided route observations and one fresh receipt.

A path observation is never a service result. Callers may wait for transport
before sending a request. Never retry a request whose delivery is uncertain.
"""
import time


class BeforeRequest(Exception):
    """No HTTP request was sent on this connection."""


def confirmed_read(label, route, read, until, *, spacing=1.0, clock=time.monotonic,
                   pause=time.sleep, report=print):
    if spacing <= 0:
        raise ValueError("positive observation interval required")
    start = clock()
    last = None
    previous = None
    attempts = 0
    changes = 0
    gaps = 0
    while clock() < until:
        ok = route()
        if clock() >= until:
            break
        if ok != previous:
            changes += 1
            report(label, "path", "confirmed" if ok else "unconfirmed", round(clock() - start, 2))
            previous = ok
        if not ok:
            last = None
            gaps += 1
        elif last is None:
            last = clock()
        elif clock() - last >= spacing:
            attempts += 1
            try:
                result = read()
            except BeforeRequest:
                report(label, "transport not ready, no request sent", attempts)
                last = None
            else:
                if clock() >= until or not route() or clock() >= until:
                    raise RuntimeError(label + ": unconfirmed path or late receipt, do not replay")
                report(label, "verified in seconds", round(clock() - start, 3),
                       "attempts", attempts, "unconfirmed observations", gaps, "transitions", changes - 1)
                return result
        pause(max(0, min(spacing, until - clock())))
    raise TimeoutError(label + ": no confirmed service result before deadline")
