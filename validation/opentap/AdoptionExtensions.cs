using InstrumentComponents.Drivers;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Drivers.Keysight;
using InstrumentComponents.OpenTap;
using InstrumentComponents.Runtime;
using InstrumentComponents.Scpi;
using InstrumentComponents.TestKit;
using OpenTap;

// A real DMM factory, a held complete READ, and the real TapThread AbortToken.
// The transport deliberately retains access while cancel cleanup is pending.
internal static class AdoptionExtensions
{
    static readonly TimeSpan Bound = TimeSpan.FromSeconds(8);
    static void Require(bool value, string message) { if (!value) throw new InvalidOperationException(message); }
    sealed class Tables : ResultListener
    {
        internal readonly List<ResultTable> Values = [];
        public override void OnResultPublished(Guid id, ResultTable value) => Values.Add(value);
    }
    sealed class Host(Script primary, Script sibling) : IScpiConnector, IAsyncScpiConnector, IMessageIo, IAsyncMessageIo
    {
        IMessageIo? sync; IAsyncMessageIo? native;
        internal readonly TaskCompletionSource Entered = new(TaskCreationOptions.RunContinuationsAsynchronously), Release = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal int Reads, Active, Drained;
        internal CancellationToken ActualReadToken;
        public MessageCapabilities Capabilities => sync?.Capabilities ?? native!.Capabilities;
        public IMessageIo Open(DriverOpenContext context) { if (context.Candidate.Endpoint.Address == "sibling") return sibling.Open(context); sync = primary.Open(context); return this; }
        public async ValueTask<IAsyncMessageIo> OpenAsync(DriverOpenContext context, CancellationToken ct = default) { if (context.Candidate.Endpoint.Address == "sibling") return await sibling.OpenAsync(context, ct); native = await primary.OpenAsync(context, ct); return this; }
        public void Write(string message) => sync!.Write(message);
        public string Query(string message) => QueryBounded(message, 256);
        public string QueryBounded(string message, int maximum)
        {
            var value = sync!.QueryBounded(message, maximum);
            if (message == ":READ?" && Interlocked.Increment(ref Reads) == 1)
            {
                ActualReadToken = InvocationCancellation.Token;
                Interlocked.Exchange(ref Active, 1); Entered.TrySetResult();
                try { Release.Task.WaitAsync(Bound).GetAwaiter().GetResult(); }
                finally { Interlocked.Exchange(ref Active, 0); Interlocked.Increment(ref Drained); }
            }
            return value;
        }
        public ValueTask WriteAsync(string message, CancellationToken ct = default) => native!.WriteAsync(message, ct);
        public ValueTask<string> QueryAsync(string message, CancellationToken ct = default) => QueryBoundedAsync(message, 256, ct);
        public async ValueTask<string> QueryBoundedAsync(string message, int maximum, CancellationToken ct = default)
        {
            var value = await native!.QueryBoundedAsync(message, maximum, ct);
            if (message == ":READ?" && Interlocked.Increment(ref Reads) == 1)
            {
                ActualReadToken = ct;
                Interlocked.Exchange(ref Active, 1); Entered.TrySetResult();
                try { await Release.Task.WaitAsync(Bound); }
                finally { Interlocked.Exchange(ref Active, 0); Interlocked.Increment(ref Drained); }
                ct.ThrowIfCancellationRequested();
            }
            return value;
        }
        public void DeviceClear() => sync!.DeviceClear();
        public ValueTask DeviceClearAsync(CancellationToken ct = default) => native!.DeviceClearAsync(ct);
        public void Dispose() { sync?.Dispose(); native?.Dispose(); }
    }
    internal static void Run() => RunAsync().GetAwaiter().GetResult();
    static async Task RunAsync()
    {
        var fixture = ProcedureDrivers.GeneratedCases.Create().Single(c => c.Id.EndsWith("|fixed-dc-failure-clear-requalify", StringComparison.Ordinal));
        foreach (var native in new[] { false, true })
        {
            var tape = fixture.Script.ToArray(); Require(tape[27].Message == ":READ?", "Independent READ position changed");
            tape[27] = tape[27] with { Response = "+1.23456789E-02" };
            var caps = new MessageCapabilities(65536, EndOfMessage:true, RawMessages:true, StatusByte:true, AddressedClear:true, BoundedQueries:true, ExclusiveSession:true);
            var script = new Script(tape, caps); var siblingScript = new Script([ScriptStep.Query(":ZERO:AUTO?", "0"), ScriptStep.Close()], caps);
            var host = new Host(script, siblingScript); var endpoint = new Endpoint("scpi", "primary"); var other = new Endpoint("scpi", "sibling");
            var board = new BusCoordinator(); var key = new BusKey("adoption-abort", 0); board.RegisterBus(key);
            BusBinding[] routes = [new(endpoint, key, new(1)), new(other, key, new(2))];
            var factory = new QualifiedScpiFactory(QualifiedScpiModel.Agilent34401A, new[] {endpoint,other}.Select(e => new QualifiedScpiBinding(e, QualifiedScpiCommissioning.GpibScpiRevision2Confirmed)).ToArray(), new CoordinatedConnector(host, board, routes), new CoordinatedAsyncConnector(host, board, routes));
            var registry = new DriverRegistry([factory]); var selected = new DriverSelection(DriverId:"keysight.34401a");
            var sync = native ? null : registry.Open(new(endpoint, new()), selected);
            var asyncHandle = native ? await registry.OpenNativeAsync(new(endpoint, new()), selected) : null;
            var sibling = registry.Open(new(other, new()), selected);
            async Task<CatalogReply> Invoke(CatalogRequest request) => native ? await asyncHandle!.InvokeAsync(request) : sync!.Invoke(request);
            var directory = Path.Combine(Path.GetTempPath(), "ic-abort-adoption-" + Guid.NewGuid().ToString("N")); Directory.CreateDirectory(directory);
            DmmInstrument resource = new() { Name="Owned fast DMM", DriverId="keysight.34401a", VisaAddress="fixture://primary" };
            InstrumentSettings.Current.Clear(); InstrumentSettings.Current.Add(resource);
            var plan = new TestPlan(); plan.ChildTestSteps.Add(new DmmPollVoltageDcStep { Instrument=resource });
            var path = Path.Combine(directory, "Abort.TapPlan"); plan.Save(path);
            var settings = new TapSerializer().SerializeToString(InstrumentSettings.Current); InstrumentSettings.Current.Clear();
            using (var stream = new MemoryStream(System.Text.Encoding.UTF8.GetBytes(settings))) ComponentSettings.SetCurrent(stream);
            plan = TestPlan.Load(path); resource = ((DmmPollVoltageDcStep)plan.ChildTestSteps[0]).Instrument;
            if (native) resource.AttachNativeDevice(asyncHandle!); else resource.AttachDevice(sync!);
            var done = new TaskCompletionSource<TestPlanRun>(TaskCreationOptions.RunContinuationsAsynchronously); var tables = new Tables(); Task<CatalogReply>? queued = null;
            Exception? primaryFailure=null;
            try
            {
                await Invoke(fixture.Calls[0]); await Invoke(fixture.Calls[1]);
                var thread = TapThread.Start(() => { try { done.TrySetResult(plan.Execute([tables])); } catch(Exception error) { done.TrySetException(error); } }, "Real DMM package adoption abort");
                await host.Entered.Task.WaitAsync(Bound);
                queued = Task.Run(() => sibling.Invoke(new DmmReadAutoZeroRequest()));
                Require(SpinWait.SpinUntil(() => board.Snapshot(key).Pending == 1, Bound), "Sibling did not queue behind actual READ");
                thread.Abort(); await Task.Delay(30);
                Require(host.ActualReadToken.CanBeCanceled && host.ActualReadToken.IsCancellationRequested, "Real READ did not observe TapThread abort cancellation");
                Require(host.Active == 1 && board.Snapshot(key).Active && !queued.IsCompleted && !done.Task.IsCompleted, "Abort released owned I/O before controlled drain");
                Require(tables.Values.Count == 0 && host.Reads == 1, "Abort published/replayed sample before drain");
                host.Release.TrySetResult(); var aborted = await done.Task.WaitAsync(Bound);
                Require(aborted.Verdict == Verdict.Aborted, "Plan did not report the actual abort: " + aborted.Verdict);
                Require(host.Drained == 1 && host.Active == 0 && tables.Values.Count == 0, "Late READ published or transport remained active");
                Require(!(await queued.WaitAsync(Bound)).IntoBoolean(), "Healthy sibling did not resume after drain");
                async Task Refuse(CatalogRequest request, DriverErrorKind kind)
                {
                    var before = script.Events.Count;
                    try { await Invoke(request); throw new InvalidOperationException("Expected explicit refusal"); }
                    catch (DriverException error) { Require(error.Kind == kind, "Wrong recovery classification: " + error); }
                    Require(script.Events.Count == before, "Refusal transferred I/O");
                }
                await Refuse(fixture.Calls[2], DriverErrorKind.SessionNeedsRecovery);
                await Invoke(fixture.Calls[4]); // Addressed clear, then the independent fresh-qualification tape.
                await Refuse(fixture.Calls[5], DriverErrorKind.InvalidArgument);
                await Refuse(fixture.Calls[6], DriverErrorKind.InvalidArgument);
                for (var i=7; i<fixture.Calls.Count; i++)
                {
                    var value = await Invoke(fixture.Calls[i]);
                    if (i == fixture.Calls.Count-1) ProcedureProof.Compare(value, fixture.Expected!, "Recovered adoption handle");
                }
                Require(!board.Snapshot(key).Active && board.Snapshot(key).Pending == 0 && !resource.IsConnected, "Adoption resource/board lifecycle leaked");
                Console.WriteLine("PASS adoption-abort:loaded-real-34401a:" + (native ? "native" : "sync") + ":token-requested:verdict-Aborted:no-result:held-board:drained:clear:requalified");
            }
            catch(Exception failure) {primaryFailure=failure;throw;}
            finally
            {
                host.Release.TrySetResult();
                try {
                    resource.Close();
                    if (sync is not null) sync.Close(); if (asyncHandle is not null) await asyncHandle.CloseAsync(); sibling.Close();
                } catch(Exception cleanup) {if(primaryFailure is not null)throw new AggregateException("Adoption assertion and cleanup both failed",primaryFailure,cleanup);throw;}
                finally {InstrumentSettings.Current.Clear(); Directory.Delete(directory, true);}
            }
            script.AssertComplete(); siblingScript.AssertComplete();
        }
    }
}
