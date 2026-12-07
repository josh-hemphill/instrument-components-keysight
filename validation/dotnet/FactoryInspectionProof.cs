using InstrumentComponents.Drivers;
using InstrumentComponents.Drivers.Keysight;
using InstrumentComponents.Runtime;
using InstrumentComponents.Scpi;
using InstrumentComponents.TestKit;

internal static class FactoryInspectionProof
{
    private static void Require(bool condition, string detail)
    {
        if (!condition)
            throw new InvalidOperationException(detail);
    }

    private static void Refuses(Action inspect, DriverErrorKind kind, string id)
    {
        try { inspect(); }
        catch (DriverException error) when (error.Kind == kind) { return; }
        throw new InvalidOperationException(id + " accepted invalid inspection");
    }

    private static async Task Prove(string scheme, bool bound, uint[]? channels, Operation expected,
        Func<Endpoint, Script, IDriverFactory> create)
    {
        var full = new MessageCapabilities(12013, EndOfMessage: true, RawMessages: true, StatusByte: true,
            AddressedClear: true, BoundedQueries: true, ExclusiveSession: true);
        foreach (var caps in new[] { new MessageCapabilities(), full })
        {
            var script = new Script([ScriptStep.Close()], caps);
            var endpoint = new Endpoint(scheme, "inspection");
            var factory = create(endpoint, script);
            var id = factory.Descriptor.Id;
            var inspector = (IScpiFactoryInspection)factory;
            var context = new DriverOpenContext(new(endpoint, new()), ConnectionOwnership.Owned);
            var inspected = inspector.InspectOperations(context, caps);
            var inventory = inspector.InspectNumericChannels(context, caps);
            Require(channels is null ? inventory is null : inventory?.Channels.SetEquals(channels) == true,
                id + " configured numeric inventory");

            var all = inspector.InspectOperations(context, full);
            Require(all.Contains(expected), id + " expected operation");
            foreach (var missing in all.Except(inspected).Take(1))
                Refuses(() => inspector.InspectOperations(context with { RequiredOperations = new HashSet<Operation> { missing } }, caps),
                    DriverErrorKind.UnsupportedOperation, id);

            var outside = context with { RequiredOperations = new HashSet<Operation> { Operation.CatalogOscilloscopeAutoset } };
            Refuses(() => inspector.InspectOperations(outside, caps), DriverErrorKind.UnsupportedOperation, id);
            Refuses(() => inspector.InspectNumericChannels(outside, caps), DriverErrorKind.UnsupportedOperation, id);
            var malformed = scheme == "scpi" ? "\u00a0scpi" : "scpi";
            DeviceCandidate At(Endpoint route) => context.Candidate with { Endpoint = route };
            Refuses(() => inspector.InspectOperations(context with { Candidate = At(endpoint with { Scheme = malformed }) }, caps),
                DriverErrorKind.InvalidArgument, id);
            if (bound)
                Refuses(() => inspector.InspectOperations(context with { Candidate = At(endpoint with { Address = "unbound" }) }, caps),
                    DriverErrorKind.InvalidArgument, id);

            var registry = new DriverRegistry([factory]);
            try
            {
                await registry.OpenNativeAsync(context.Candidate, new(DriverId: id));
                throw new InvalidOperationException(id + " admitted an unconfigured native connector");
            }
            catch (DriverException error) when (error.Kind == DriverErrorKind.UnsupportedExecutionMode) { }
            Require(script.Opens == 0, id + " opened during inspection or refusal");
            using (var actual = factory.Open(context))
                Require(actual.Operations.SetEquals(inspected), id + " initial open operation set");
            script.AssertComplete();
            Require(script.Opens == 1 && script.Closes == 1, id + " comparison lifetime");
        }
    }

    internal static async Task RunAsync()
    {
        await Prove("hpib", true, [7], Operation.CatalogDataAcquisitionMeasureVoltageDc, (ep, io) =>
            new Hp3497Factory([new(ep, new(true, true, [new(7, 0, 0, Hp3497Module.Option010, Hp3497Compensation.None)]))], io));
        await Prove("scpi", true, [7, 101], Operation.CatalogSwitchCloseChannel, (ep, io) =>
            new Hp34980Factory([new(ep, new(Hp34980Commissioning.NoAutonomousActionsConfirmed,
                [new(7, 1, 1, Hp34980Module.Hp34937A), new(101, 2, 1, Hp34980Module.Hp34922A)], []))], io));
        await Prove("hpib", true, null, Operation.CatalogSpectrumAnalyzerFetchCompletedTimeTrace, (ep, io) =>
            new Hp3585Factory([new(ep, Hp3585Commissioning.QualifiedNativeTraceNormalModeConfirmed, UngatedZeroSpanConfirmed: true)], io));
        await Prove("hpib", false, null, Operation.CatalogCounterMeasureFrequency, (_, io) =>
            new Hp5334Factory(Hp5334Model.Hp5334A, Hp5334Commissioning.NativeInternalGatingConfirmed, io));
        await Prove("hpib", true, null, Operation.CatalogRfSignalGeneratorConfigure, (ep, io) =>
            new HpRadioFactory(HpRadioModel.Hp8920A, [new(ep, new(HpRadioModel.Hp8920A, "A.18.00",
                HpRadioAttenuator.Electronic, HpRadioInputPower.Standard, HpRadioSourcePort.RfInOut,
                HpRadioReceiverInput.RfInOut, HpRadioCommissioning.Confirmed))], io));
        await Prove("scpi", true, null, Operation.CatalogFunctionGeneratorReadFrequency, (ep, io) =>
            QualifiedScpiFactory.For33120A([new(ep, QualifiedScpiCommissioning.ContinuousSine50OhmVppOutputChangesAuthorized)], io));
        await Prove("scpi", true, null, Operation.CatalogFunctionGeneratorSetLoad, (ep, io) =>
            new Source332xFactory(Source332xModel.Agilent33220A,
                [new(ep, Source332xCommissioning.NormalModeOutputProgrammingAuthorized)], io));
        Console.WriteLine("PASS passive initial operations, numeric inventories, zero-I/O admission and registry mode refusal across seven Keysight families");
    }
}
