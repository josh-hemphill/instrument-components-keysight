#!/usr/bin/env python3
"""Rebase the historical wire oracles onto the procedure contract."""

import argparse
from collections import Counter
from copy import deepcopy
import json
from pathlib import Path
import re
import subprocess


BASELINE = "150d61f33c0d783c39f809edad4423900a78001b"
FILES = ("gap-cases.json", "extended-cases.json")
TRACKING_CASE = "keysight.hp3585b|X|tracking-reenable-known-intent"


def message(step):
    return step.get("message", step["kind"])


def write(command):
    return {"kind": "write", "message": command}


def query(command, response):
    return {"kind": "query", "message": command, "response": response}


def d7_proof(step):
    assert message(step) == "D7,T4" and step["kind"] == "raw"
    assert step["maxBytes"] == len(step["response"].encode("ascii")) == 173
    return deepcopy(step)


def counter_script(script, counts):
    for step in script:
        yield step
        if message(step) == ":CONF:TINT (@1),(@2)":
            yield write(':SENS:EVEN2:FEED "INP2"')
            yield query(":SENS:EVEN2:FEED?", '"INP2"')
            counts["counter-separate-feed"] += 1


def dmm_script(script, counts):
    admission = {':DATA:FEED RDG_STORE,"CALC"', ':DATA:FEED RDG_STORE,""', ":FETC?"}
    for idx, step in enumerate(script):
        if message(step) in admission:
            settings = []
            for prior in reversed(script[:idx]):
                if prior["kind"] != "query":
                    break
                settings.append(prior)
                if message(prior) == ":FUNC?":
                    break
            commands = [message(prior) for prior in reversed(settings)]
            assert commands in [
                [":FUNC?", ":VOLT:DC:RANG:AUTO?", ":VOLT:DC:NPLC?", ":VOLT:DC:RANG?"],
                [":FUNC?", ":VOLT:AC:RANG:AUTO?", ":DET:BAND?"],
            ], commands
            yield query(":CALC:STAT?", "0")
            counts["dmm-math-off"] += 1
        yield step


def capture_guard(case, script):
    operations = {call["operation"] for call in case["calls"]}
    if not operations.intersection({"SpectrumAnalyzerFetchTrace", "SpectrumAnalyzerFetchSpectrum"}):
        return None

    commands = [message(step) for step in script]
    if "DG" in commands:
        start = commands.index("DG")
        if "SpectrumAnalyzerFetchTrace" in operations:
            # The legacy units check precedes normalization. Retain it, even
            # when the later D7 is deliberately damaged by the fixture.
            proof_idx = start - 1
            capture_status_idx = start - 2
        else:
            proof_idx = commands.index("D7,T4", start)
            capture_status_idx = start - 1
    elif case["id"].endswith("legacy-dbv-refused-SpectrumAnalyzerFetchTrace"):
        proof_idx = commands.index("D7,T4")
        capture_status_idx = proof_idx - 1
    else:
        assert case["id"].split("|")[-1] in {"unknown-impedance", "clear-invalidates-calibration"}
        # These fail locally because there is no known physical input.
        return None

    assert commands[capture_status_idx] == "status"
    return capture_status_idx, d7_proof(script[proof_idx])


def analyzer_script(case, counts):
    script = case["script"]
    if case["id"] == TRACKING_CASE:
        assert [message(step) for step in script[9:]] == [
            "status", "TO1", "CS250.1HZ", "AC1", "status", "close"
        ]
        script = script[:9] + script[-1:]
        del case["expected"]
        case["expectedError"] = "InvalidArgument"
        counts["tracking-intent-refusal"] += 1

    guard = capture_guard(case, script)
    for idx, step in enumerate(script):
        command = message(step)
        if guard and idx == guard[0]:
            yield guard[1]
            counts["fresh-capture-domain"] += 1
        if re.fullmatch(r"R\d{2}", command):
            assert message(script[idx - 1]) == message(script[idx + 1]) == "status"
            yield d7_proof(script[idx + 2])
            counts["input-range-domain"] += 1
        span = re.fullmatch(r"FS(\d+)HZ", command)
        if span:
            step = write(f"FS{span[1]}.0HZ")
            counts["span-decimal-wire"] += 1
        yield step
        if command == "AC1":
            assert message(script[idx + 1]) == "status"
            mode = next(message(prior) for prior in reversed(script[:idx]) if message(prior) in {"TO0", "TO1"})
            yield {"kind": "raw", "message": "D6,T4", "bytes": [128, 29 if mode == "TO1" else 30], "maxBytes": 2}
            counts["tracking-calibration-d6"] += 1


def migrate(data):
    result = deepcopy(data)
    counts = Counter()
    for case in result["cases"]:
        instrument = case["id"].split("|")[0]
        if instrument == "keysight.53132a":
            case["script"] = list(counter_script(case["script"], counts))
        elif instrument == "keysight.34401a":
            case["script"] = list(dmm_script(case["script"], counts))
        elif instrument == "keysight.hp3585b":
            case["script"] = list(analyzer_script(case, counts))
    return result, counts


