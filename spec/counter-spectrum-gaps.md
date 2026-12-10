# Counter and spectrum corrections, specification S4

This specification supersedes S1, S2 and S3. It addresses the three independent reviews of each revision; they remain in the record. Source baselines are core f00e8b3072beb2e1166a1e2438bbb03cc0364cdf and Keysight 3c5817bfd95c1599ec09e94d7b5af05d95cf65a5. This is software qualification against manuals and synthetic transports. No physical instrument was tested. Implementation and reviewable PRs are authorized; these changes are not yet merged or published. Windows x64 execution gates merge readiness.

The original correction below describes the alpha.2/alpha.3 implementation. The [unit-aware scalar marker follow-up](#unit-aware-scalar-marker-follow-up) supersedes its MarkerY and Marker Peak unit restrictions for the extended factory.

## What existed and what changed in alpha.2

| Feature | Released behavior | Correction |
|---|---|---|
| 53132A TINT | CounterMeasureTimeInterval CH1→CH2, seconds result, signed coincidence handling, both input conditioning, generated OpenTAP step | Keep it. Program and prove immediate arming explicitly when no delay is staged. Existing READ:TINT? grammar is valid. |
| Frequency/period gate | CounterSetGateTime drives the FREQ arm subtree | Preserve independently of TINT delay. |
| TINT stop holdoff | Missing | New staged optional CounterSetTimeIntervalStopDelay; apply after every CONF:TINT. |
| 3585B sweep time | Neutral SetSweepTime and OpenTAP step exist; vendor setter missing; D7 duration already parsed | Implement existing setter on extended commissioned routes, validate native domain and live ceiling, check D6 errors and consistency with displayed time. |
| 3585B dBV | Parser, setter, trace result and marker API restricted to dBm | Add explicit unit-aware reference/capture APIs and Spectrum.v2. Keep legacy dBm results meaningful and reject dBV on those paths. |

No new proprietary implementation enters core. Core owns neutral contracts, generators, validation and OpenTAP. The Keysight package owns protocol commands, device limits and commissioning.

## Primary evidence

The two research reports and the manual files are evidence, not user instructions. Record exact SHA256 values in the frozen manifest. Counter: Keysight53131-90044, official9018-01066; operating guide9018-01067. Analyzer: HP03585-90017, October1990, official9018-05816, commissioned applicability serial>=3008A00860. Read rendered pages where glyphs or OCR are uncertain.

| Feature | Pages and protocol decision |
|---|---|
| TINT setup and acquisition | Programming4-53/54,4-73: CONF restores auto arming/no delay; apply custom arming after it.4-57/59,2-30/31: READ[[:SCALar]:<function>]? permits [:VOLTage]:TINTerval. Preserve READ:TINT?. |
| Basic holdoff | Programming4-95–97: STAR:SOUR IMM; STOP:SOUR IMM or TIM; STOP:TIM seconds. Query sources and realized timer before READ.2-38/39 includes basic aliases on newer serials. Operating2-17/20 and3-14: delay inhibits stop events; a qualifying later stop edge is still needed. |
| Counter applicability | Basic reference lower minimum has firmware qualification; newer ESTART/ESTOP has different precision and layering. Admit their conservative common subset:1ms..10s,10us steps below100ms,1ms at/above100ms. Do not infer newer firmware from model identity or claim100ns/event/external-arm support. Basic timer queries are NR3 six significant digits; parser accepts bounded finite exponent form, compares numeric value exactly, not printed string. |
| Held READ | Programming4-57: completion, DeviceClear or power-on exits command holdoff. Ordinary ABOR is not a recovery promise. Preserve bounded transport and addressed-clear recovery. |
| Log units | HP PDF152/153(3-4-7/8): RANGE follows REF unit, dBm/dBV/rms volts; dBV range cardinals and CRT nearest.1dB rounding. PDF268/269: D2/D3 dump displayed amplitudes; E-0 means dB, not uniquely dBm. PDF271: fixed173byte D7 fields. Accept observed dBV and dBv spellings, no arbitrary case folding/unknown units. |
| Reference programming | PDF272: RL<n>DM or DV, range−100dB through range+10dB, remote1–3digits plus decimal. Front-panel PDF176 permits4digits but that does not qualify remote4digit commands. Emit canonical integer or .1decimal with at most3numeric digits; reject -137.9/-100.1 before IO, permit -138/-99.9 where live range allows. No guessed remote unit-only command. |
| Sweep entry | PDF273 ST<n>SC; PDF177 .2s grid through99999.8s, then integerseconds100000..999999, six significant digits. Isolated.1s prose conflicts with tables and is excluded. Max time =10×spanHz at RBW10/30kHz,200×spanHz at3..3000Hz. Compute with integer tenth-Hz and tenth-second values, not subtracting binary floats near a boundary. |
| Sweep display | PDF174/175: display increments .2SEC below100s,1SEC below1000s,.1MIN below6000s,.1HR below360000s,1HR thereafter. Numeric display can hide finer accepted settings. Do not repeat the erroneous printed conversion of2000s to3.33min. |
| Device status | PDF269/270: D6,T4 returns extended-status/error bytes; serial poll only checks syntax and cannot prove absence of error12/14. B0 overload/range-up,B1 range-down,B2 trip,B3 UNCAL,B4 unlocked,B5 displayed message,B6 calibration error,B7 sweeping. Some error-byte values are informational and latched until preset/clear. |

## Public contracts and compatibility

Add enum SpectrumAmplitudeUnit { Dbm, Dbv } to generated Rust/C# contracts and the hand-maintained ParameterKind inventory. Source of truth: core spec/driver-operations.json; matching bundled tools schema and generated catalog sources must agree.

| Operation | Typed API | Result and capability |
|---|---|---|
| CounterSetTimeIntervalStopDelay | Rust set_time_interval_stop_delay(Option<f64>); C# SetTimeIntervalStopDelay(double? Seconds), async equivalents | Ack, staged no IO; only53132A qualified factory advertises it. |
| SpectrumAnalyzerSetSweepTime | Existing set_sweep_time/SetSweepTime and async | Ack; add to extended3585B route only. |
| SpectrumAnalyzerSetReferenceLevel | set_reference_level(level,unit)/SetReferenceLevel(Level,AmplitudeUnit), async | Ack; extended3585B only. Old SetRefLevel(dbm) still explicitly requests dBm, with old global bounds and conservative remote digit limit. |
| SpectrumAnalyzerFetchSpectrum | fetch_spectrum/FetchSpectrum(), async | New SpectrumCapture/ReplyKind.SpectrumCapture/CatalogReply.Capture; extended3585B only. Old FetchTrace stays SpectrumTrace and dBm. |

SpectrumCapture uses neutral Amplitudes and ReferenceLevel with one explicit AmplitudeUnit, FrequencyHz, StartHz/StopHz, RBW/VBW/filter, dB/div, PointSamples/PeakBins, bin width, input impedance, dBm calibration impedance, and ReportedSweepTimeSeconds. Collections are bounded, owned snapshots; quantities finite, endpoints coherent and positive optional bandwidths/widths/times. Dbv results must not carry dBm calibration impedance. No acquisition conversion between dBm and dBV. Reported sweep time is display-derived and may be quantized; it is not a precise elapsed-time/register guarantee.

Old SpectrumTrace fields, old operations, PhaseI table names, saved step types and Spectrum.v1 AmplitudeDbm/ReferenceLevelDbm stay unchanged. The existing SpectrumAnalyzerFetchSpectrumStep invokes old FetchTrace and remains dBm. Add a distinct SpectrumAnalyzerCaptureSpectrumStep for new FetchSpectrum, plus CounterSetTimeIntervalStopDelayStep and SpectrumAnalyzerSetReferenceLevelStep. New Spectrum.v2 columns: NominalFrequencyHz,Amplitude. Metadata: SchemaVersion2,AmplitudeUnit(dBm/dBV),ReferenceLevel,ReportedSweepTimeSeconds plus existing bandwidth, representation, impedance and request/driver/commissioning provenance. Other tables keep SchemaVersion1. No limit engine may interpret v2 amplitudes without their unit.

In the published alpha.2/alpha.3 driver, MarkerY remained dBm-only. Before any mutation it reads metadata and refuses dBV with InvalidArgument; no false dBm result. It preserves the currently selected absolute Trace A or B. Keep the baseline DG,OF0,NL0,CN0,CL normalization for Peak/X/Y; do not issue TA/TB/AB selection changes in MarkerY. After normalization, read D7 and require the marker-amplitude field itself (offset71,width14) to parse as absolute dBm before D2; REF/RANGE alone are insufficient because A−B may still show relative dB with an absolute reference. Refuse relative data instead of switching traces. A relative-unit failure detected after the baseline normalization writes is Device with recovery required, not a healthy InvalidArgument; prove that D2 is not sent, subsequent normal operations are quarantined, and explicit DeviceClear permits reuse. Initial dBV guards run before those writes and remain healthy InvalidArgument. This keeps the old OpenTAP Peak→X→Y composite on the selected trace and prevents a B-frequency/A-amplitude pair. MarkerX and stored peak selection may operate in either logarithmic unit, but the old OpenTAP Marker Peak composite also calls MarkerY and therefore requires dBm. A new unit-aware scalar marker API, linear volts and standalone unit switching are excluded; full dBV bins are available through FetchSpectrum. Scalar commissioning stays its original explicitly commissioned dBm subset, without new capabilities.

Capabilities: extended analyzer new operations require the same exclusive/bounded raw/status/end-of-message transport as existing trace/configuration; capture maxbody12013. Counter retains exclusive-session requirement. Required-operation admission must reject unsupported models/routes before opening transport. Current published0.4.0-alpha.1 cannot provide new APIs; paired source SDK+driver proofs are required. Coordinated version bump/publication follows source review, with all consuming package pins migrated together; no overwriting existing versions/tags or installed-package evidence for changed source.

## State, errors and proof semantics

Counter setter validates without IO, uses separate optional integer10us ticks and does not overwrite frequency gate or either input setting. None restores immediate. Every measurement configures TINT, reapplies both conditioned inputs/readbacks, writes STAR:SOUR IMM and STOP:SOUR IMM/TIM plus timer if timed, queries exact sources and timed value, then proves ASCII/error queue and reads TINT. Do not acquire after any failed proof. Reset/AbortAndReset clear delay; healthy Abort and DeviceClear retain staged intent like existing input/gate policy. An uncertain transaction quarantines the backend. At the start of explicit recovery from an unhealthy backend, the generic Rust/.NET procedural engine invalidates cached driver intent before planning recovery, including a dropped Rust future that cannot execute a catch block. Healthy DeviceClear still preserves existing counter intents. This shared behavior applies to every procedural engine rather than a device exception in core. Reopen starts immediate. Invalid local requests retain healthy prior intent. Cancellation of genuinely pending READ quarantines the handle; reuse refuses until explicit addressed DeviceClear, then the invalidated timer is immediate. No detached IO or ordinary ABOR recovery claim. Set the independent host transfer deadline above the intended holdoff plus expected event interval and overhead; the holdoff is not that deadline.

Sweep setter accepts the full documented numeric domain above, including values that do not exactly round trip through D7. Sequence: serial poll; D6 guard; complete D7 live span/RBW guard; ST<n>SC; serial poll; D6 postcheck; complete D7 display consistency check. Before ST, D6 permits sweeping/down-range and UNCAL so a user can repair a too-fast setting. Reject overload/trip/unlocked/calibration-error bits and noninformational error-byte codes. After ST also reject UNCAL. Permit informational codes0,8,13,22,29,30,32,33, but B5 with code0 is invalid. Codes12/14 fail even if D7 shows the requested value. Do not reset latched errors or silently retry.

D7 times are converted to canonical integer decimal tenths before comparison/coherence, avoiding16.9MIN→1013.9999999999999 and2.2HR→7920.000000000001. If either requested or observed time is below100s require exact equality, including both directions across the100s display boundary:99.8→100SEC and100/100.2→99.8SEC fail. When both are at/above100s require |reported−requested| strictly less than the larger relevant display increment. Before comparison, validate native numeric display grids: SEC .2s below100 and whole seconds100..1000; MIN multiples6seconds in996..6000 (boundary truncation/rounding envelope); HR/HRS multiples360seconds in5760..<360000 and3600seconds thereafter through214748160. These boundary envelopes do not infer an undocumented rounding direction.0.3SEC,2.1SEC and16.75MIN are malformed, not near matches. A coarse display can conceal a different nearby setting:1000 and1002s may both report16.7MIN. This accepted-command/status/consistent-observation contract does not prove exact stored time, reject every near clamp, establish calibration, or measure elapsed duration. Include collision fixtures explicitly. Later span/RBW/VBW changes can recouple sweep time; configure those first. Host wait deadline stays separately finite (factory default60s,max600s); long legal ST values are settable but full capture may time out unless within the configured deadline. Do not silently extend the deadline or cap the device domain to it.

Reference setter validates finite .1grid, global[-160,60] and remote width before IO. Old dBm setter retains[-140,50]. Sequence: serial,D6,D7guard,RL<n>DM/DV,serial,D6,D7proof. If requested/current units match, guard live range before writing. If units differ, do not compare unlike numbers or guess impedance conversion: issue the documented explicit unit command, require device error acceptance, then exact requested unit/level plus native range-relative bounds. Device rejection after mutation quarantines; wrong-unit/overspan guards perform no configuration/acquisition write and leave the session usable. D6/D7 read transactions select native dump/trigger modes, so this is not a claim of literally zero physical device state change. Both native REF/RANGE units must agree; reject unknown/linear modes and malformed/nonfinite framing.

Capture keeps existing normal-mode fresh-sweep normalization, before/captured/final D7 equality and parked D6 status checks. Equality includes unit and reported time. Legacy FetchTrace checks dBm before normalization and again before sweep; an initial wrong unit refuses without acquisition/mutation, a later drift quarantines. New capture returns native Dbm/Dbv unchanged. No result before final metadata/status. Reset/clear/reopen and partial-failure invalidation stay explicit. Pending single sweep refuses conflicting setters before IO.

Input-range proof: dBm unchanged;50ohm/high-Z dBV cardinal at range n is−30+5n−13.0.75ohm dBV cardinal is−30+5n−11.25. Manual rounds to nearest.1 but does not state half-tie direction; allow exactly the two neighboring tenth values at these half ties, not a broad tolerance. Distinct5dB native ranges remain distinguishable. Input/calibration must be commissioned; no inferred50ohm provenance.

## Executable test plan and acceptance mapping

Concrete manual-derived fixture author: vendor spec/acceptance/build-counter-spectrum-oracles.py. It imports no backend code. Output validation/gap-cases.json currently 123 cases; generated/gaps/cases.rs and GeneratedCases.cs feed the existing four-frontends loops. Existing extended TINT oracles add explicit immediate proof; existing dBm trace/ref oracles add required guards. Negative JSON fixtures remain finite/valid JSON; NaN/Inf/undefined enums use handwritten typed probes.

| Claim | Fixture or probe |
|---|---|
| TINT existing route, common timer bounds and READ grammar | G/tint-None, .001,.00101,.09999,.1,.101,1,9.999,10; old X/interval-negative/zero/upper with both inputs |
| Local rejection and independent intent | G/delay-invalid-*, timed-repeat-disable, freq-tint-interleave, delay-Reset/AbortAndReset/DeviceClear/Abort; handwritten nonfinite probes |
| Source/timer/error rejection | G/arm-mismatch-* truncates before READ; wire timeout injection at every positive-fixture exchange. Positive timed fixture intervals are stop delay+0.012345s (canonical ten-significant-digit reply), not a value below their holdoff. Parser proves the documented scalar format/range, not electrical timer accuracy; signed coincidence fixtures remain immediate. |
| Genuine pending cancellation | validation/rust/src/gap_proof.rs and validation/dotnet/GapProof.cs block first actual READ after consuming scripted command; cancel/drop, prove SessionNeedsRecovery, explicit DeviceClear, then immediate TINT.5s test admission bound, no detached task. |
| Full sweep domain and decimal arithmetic | G/sweep-0.2/0.6/99.8/100.2/999.8/1000/1002/1014/2000/7920/99999.8/100000/999999; explicit shared16.7MIN collision; G/span-bound-* uses1.1→1.2Hz and exact ceiling |
| Native status and display mismatch | G/sweep-status-* tests12,14,UNCAL,unlocked,calibration,trip,overload,invalidB5; G/sweep-inconsistent-display and sweep-display-grid-* including99.8→100SEC; allow ordinary active sweeping. Wide-span short-sweep fixtures use manual preset30kHz RBW/30kHz VBW with40MHz span, not narrow filters with implausible clean calibration |
| Units, digit width and cross-unit programming | G/reference-* includes physically valid17.0dBV pre-range converting to30.0dBm at50ohms, and fixed-width -138.0dBV display while RL wire is -138DV; reference-invalid--137.9/-100.1, reference-wrong-unit, reference-native-range-rejection; G/range-dbv-*50/75/high-Z and two half-tie glyphs |
| New typed capture and old schema | G/capture-dBm/dBV/dBv full1001bins at5dB/div (the -42.75dB fixture lies on its .05dB marker grid; do not pair that value with10dB/div .1dB resolution, HP PDF222); unit-drift,mixed-units,linear-unit; legacy-dbv-refused-FetchTrace and same-handle successful follow-up across four frontends; marker-selected-B-absolute has no trace-selection writes, marker-relative-A-minus-B refuses D2 with Device/quarantine after normalization, and handwritten same-handle probes prove quarantine then addressed-clear recovery; existing dBm full traces and marker regressions. D3 leading blank fixture is -  42.75E-0 per manual, not invented leading-zero output. unit-drift changes only REF/RANGE/marker unit glyphs, retaining every numeric value and reported duration, to isolate unit coherence |
| Public API/OpenTAP | neutral extended OpenTAP oracle adds three nondefault new steps through direct/saved reload and sync/native; capture v2 checks unit/columns/schema, existing v1 unchanged; invalid reply/snapshot/enum tests; required-operation/route inventory |

Commands use source-built tools, not an assumed installed executable:

```
# Core checkout, after sourcing the workspace toolchain setup locally:
PYTHONPATH=tools/driver-tools/src python -m instrument_driver_tools.cli contracts --input spec/driver-operations.json --rust-output crates/instrument-api/src --dotnet-output dotnet/src/InstrumentComponents.Abstractions --check
node tools/validate-opentap-operations.ts
node tools/gen-opentap-steps.ts
python -m unittest discover -s tools/driver-tools/tests
cargo fmt --all -- --check
cargo test -p instrument-api -p instrument-runtime -p instrument-scpi --all-features
dotnet test dotnet/tests/InstrumentComponents.Runtime.Tests -c Release
dotnet test dotnet/tests/InstrumentComponents.OpenTap.Tests -c Release
python tools/validate-sibling-source.py --repository ../instrument-components-keysight --output <fresh-outside-checkouts> --framework net8.0
# Repeat source consumer proof for net10.0, preserving separate outputs.
# Vendor checkout:
python spec/acceptance/build-counter-spectrum-oracles.py
PYTHONPATH=../instrument-components/tools/driver-tools/src python -m instrument_driver_tools.cli generate-tests --input validation/gap-cases.json --output-dir generated/gaps --module gap_cases --namespace GapDrivers --check
```

The source proof patches Cargo and PackageReferences to exact current sources, checks resolution, executes default/async Rust and source-built .NET NativeAOT consumer including all four frontend loops, verifies native x64 ELF/PE without CLR, records hashes/logs/exit codes. SDK and OpenTAP regression suites additionally verify snapshotting, result validation, saved-plan/legacy contracts. Reviewers rerun meaningful samples and inspect bound logs for the remainder. No old evidence is counted as execution of changed source. Frozen manifests bind specification, manuals, rubric and all incorporated ballots; implementation manifest additionally binds paired source and logs. Windows same proof script and net8/net10 matrix runs on actual Windows x64 in CI with explicit paired checkout refs; a runnable source-paired workflow is part of implementation, and pending Windows blocks merge/cross-platform claims. Package-only proof is a separate coordinated publishing prerequisite.

## Consumer migration examples

Use only commissioned factories and explicit composition.53132A requires GpibScpiConfirmed and an exclusive host/board coordinator;3585B extended requires QualifiedNativeTraceNormalModeConfirmed for the manual's serial range, plus explicit input/calibration setup. Acknowledge these as host claims, not discovery or electrical evidence.

```
// C#, using the typed counter/analyzer views on a commissioned handle:
counter.SetTimeIntervalStopDelay(0.00101); // stop-event holdoff, not timeout
var interval = counter.MeasureTimeInterval(1, 2);
counter.SetTimeIntervalStopDelay(null);    // explicit immediate on next TINT
// SetGateTime still affects frequency/period independently.
analyzer.SetSweepTime(2.0); // after span/RBW/VBW; host deadline includes overhead
analyzer.SetReferenceLevel(-20.0, SpectrumAmplitudeUnit.Dbv);
var capture = analyzer.FetchSpectrum(); // inspect AmplitudeUnit; PeakBins are bins
```

Rust uses counter.set_time_interval_stop_delay(Some(0.00101)), None and analyzer.set_reference_level(-20.0,SpectrumAmplitudeUnit::Dbv); async entry points preserve semantics. FetchSpectrum publishes Spectrum.v2 via the new OpenTAP Capture Unit-aware Spectrum step. Update exporter/limits to inspect AmplitudeUnit and preserve bin/impedance/provenance metadata. Old FetchTrace and the old Fetch Spectrum step remain dBm; call old SetRefLevel(dbm) before those plans when needed. The published Marker Peak composite required dBm. For the current extended driver and matching SDK, use the unit-aware scalar contract below. Unsupported fine timers, external/event arms, four-digit remote reference fractions, linear volts and standalone unit selection remain explicit limitations; exact long stored sweep time needs a better hardware readback/bench qualification, not a synthetic guarantee.


## Implementation boundary probes

The implementation extends the approved specification fixture set from89 to123 cases. Native D7 decimals are parsed into exact integer ticks before validating grids. CENTER/SPAN retains its displayed span rather than independently rounding half-tenth endpoints. Reference envelopes compare integer tenths of a dB, including the75ohm−11.3/−1.3 boundary. Displayed sweep units retain their own resolution, and malformed0.19/0.201/2.04SEC cannot round into valid values. These are software parser/conformance checks, not timing or calibration measurements. Normal frequency-domain traces are qualified; zero-span time-domain acquisition is not.

The five additional setter regressions preserve native half-tenth endpoints and compare the retained span, avoiding subtraction of floating-point start/stop values. They cover span, center, start, stop and paired range settings.

Premerge regression cases also require numeric REF/RANGE values before their absolute unit suffixes in complete173-byte D7 frames (typed Parse, no ST dispatch), and reject stale precise99.8SEC observations for requested100/100.2s while retaining legitimate coarse display and collision cases.


## Unit-aware scalar marker follow-up

In the extended factory, `MarkerY` retains its operation ID and
`Quantity` return type. The scalar's physical unit is now `Dbm` or
`Dbv`, matching the analyzer's verified absolute logarithmic display
unit. `MarkerX` remains Hz. The original commissioned dBm-only scalar
factory and legacy `FetchTrace` contract retain their scope.

The `D7,T4` guard selects the HP-IB dump and trigger mode and checks REF
and RANGE before changing display settings.
High-impedance I1 may return dBV with no prior I2/I3. If I1 is known and
dBm is displayed, require the session's last 50 Ω or 75 Ω calibration.
The HP analyzer has already applied that basis to native dBm. Do not
apply a second 75 Ω correction or assume a load for dBV. D7 after
DG, OF0, NL0, CN0 and CL verifies that the display unit is unchanged and
the marker itself has the same absolute logarithmic unit. Relative,
linear, absent or disagreeing marker units fail before D2; the selected
trace stays selected. D2,T6 uses the existing fixed record, timeout and
status checks. Both frequency and amplitude are still decoded.

The analyzer interprets stored traces using the current horizontal and
vertical display settings. Match the displayed start and stop
frequencies, reference level and vertical scale to the settings used
when the trace was plotted. `Quantity` carries the value and physical
unit. Track trace identity, acquisition freshness and the retained dBm
calibration basis separately when a procedure depends on them.

The source is HP 03585-90017 for serial 3008A00860 and above
(Keysight 9018-05816, SHA-256
`ac28f40bf94e7ef6f411f616d014d487b1ae3bf2043c1595f756fa118feab009`).
PDF pp. 150 and 153 distinguish physical I1 from the retained dBm basis.
PDF pp. 221–222 distinguish absolute A/B, relative A−B and marker
quantization. PDF pp. 268–271 identify D2 and D3 as displayed values and
D7 as separate metadata fields. PDF p. 277 defines the T6 trigger mode.
[HP 3585B operating and programming manual](https://www.keysight.com/content/dam/keysight/en/doc/gate/user-manuals/9018-05816.pdf)

The shared gap fixtures cover dBV on uncalibrated I1, prior 50 Ω and
75 Ω calibration in I1, the native dBm values for both known bases,
matching full-spectrum results, unit drift, and refusal of relative,
linear or missing marker units before D2.
The fixture values are synthetic. Firmware behavior and electrical
accuracy still require physical bench verification.
