using InstrumentComponents.Drivers;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Drivers.Keysight;
using InstrumentComponents.Runtime;
using InstrumentComponents.Scpi;
using InstrumentComponents.TestKit;
internal static class GapProof
{
    private static readonly MessageCapabilities Caps=new(65536,EndOfMessage:true,RawMessages:true,StatusByte:true,AddressedClear:true,BoundedQueries:true,ExclusiveSession:true);
    private sealed class PendingHost(Script script):IAsyncScpiConnector
    {
        internal readonly TaskCompletionSource Entered=new(TaskCreationOptions.RunContinuationsAsynchronously);
        public async ValueTask<IAsyncMessageIo> OpenAsync(DriverOpenContext context,CancellationToken cancellationToken=default)=>new Io(await script.OpenAsync(context,cancellationToken),this);
        private sealed class Io(IAsyncMessageIo inner,PendingHost owner):IAsyncMessageIo
        {
            private bool _blocked;
            public MessageCapabilities Capabilities=>inner.Capabilities;
            public ValueTask WriteAsync(string message,CancellationToken token=default)=>inner.WriteAsync(message,token);
            public ValueTask<string> QueryAsync(string message,CancellationToken token=default)=>QueryBoundedAsync(message,256,token);
            public async ValueTask<string> QueryBoundedAsync(string message,int max,CancellationToken token=default)
            {
                var reply=await inner.QueryBoundedAsync(message,max,token);
                if(message==":READ:TINT?"&&!_blocked){_blocked=true;owner.Entered.TrySetResult();await Task.Delay(Timeout.InfiniteTimeSpan,token);}
                return reply;
            }
            public ValueTask DeviceClearAsync(CancellationToken token=default)=>inner.DeviceClearAsync(token);
            public void Dispose()=>inner.Dispose();
        }
    }
    private static void Require(bool condition,string message){if(!condition)throw new InvalidOperationException(message);}
    public static async Task RunAsync()
    {
        var endpoint=new Endpoint("scpi","gap-probe");var candidate=new DeviceCandidate(endpoint,new());var selection=new DriverSelection(DriverId:"keysight.53132a");
        var script=new Script([ScriptStep.Close()],Caps);
        var factory=new QualifiedScpiFactory(QualifiedScpiModel.Agilent53132A,[new(endpoint,QualifiedScpiCommissioning.GpibScpiConfirmed)],script);
        var registry=new DriverRegistry([factory]);using(var handle=registry.Open(candidate,selection)){
            foreach(var v in new[]{double.NaN,double.PositiveInfinity,double.NegativeInfinity}){
                try{handle.Invoke(new CounterSetTimeIntervalStopDelayRequest(v));throw new InvalidOperationException("Nonfinite delay accepted");}catch(DriverException e){Require(e.Kind==DriverErrorKind.InvalidArgument,"Nonfinite error");}
            }
            handle.Invoke(new CounterSetTimeIntervalStopDelayRequest(.001));
        }script.AssertComplete();
        foreach(var request in new CatalogRequest[]{new SpectrumAnalyzerSetReferenceLevelRequest(0,(SpectrumAmplitudeUnit)99),new SpectrumAnalyzerSetReferenceLevelRequest(double.NaN,SpectrumAmplitudeUnit.Dbv),new SpectrumAnalyzerSetSweepTimeRequest(double.PositiveInfinity)}){
            try{request.Validate();throw new InvalidOperationException("Invalid typed spectrum argument accepted");}catch(DriverException e){Require(e.Kind==DriverErrorKind.InvalidArgument,"Typed validation kind");}
        }
        var cases=GapDrivers.GeneratedCases.Create();var timed=cases.Single(c=>c.Id.EndsWith("tint-0.00101",StringComparison.Ordinal));var immediate=cases.Single(c=>c.Id.EndsWith("tint-None",StringComparison.Ordinal));
        script=new Script(timed.Script.Take(timed.Script.Count-1).Append(new ScriptStep("clear")).Concat(immediate.Script),Caps);
        var native=new PendingHost(script);factory=new(QualifiedScpiModel.Agilent53132A,[new(endpoint,QualifiedScpiCommissioning.GpibScpiConfirmed)],script,native);registry=new([factory]);
        var device=await registry.OpenNativeAsync(candidate,selection);
        try{
            await device.InvokeAsync(new CounterSetTimeIntervalStopDelayRequest(.00101));using var cancel=new CancellationTokenSource();var request=new CounterMeasureTimeIntervalRequest(1,2);
            var pending=device.InvokeAsync(request,cancel.Token);await native.Entered.Task.WaitAsync(TimeSpan.FromSeconds(5));Require(!pending.IsCompleted,"TINT must remain pending");cancel.Cancel();
            try{await pending;throw new InvalidOperationException("Pending cancellation succeeded");}catch(OperationCanceledException){}
            try{await device.InvokeAsync(request);throw new InvalidOperationException("Uncleared session reused");}catch(DriverException e){Require(e.Kind==DriverErrorKind.SessionNeedsRecovery,"Cancelled TINT quarantine");}
            await device.InvokeAsync(new DeviceClearRequest());await device.InvokeAsync(request);
        }finally{await device.CloseAsync();}
        script.AssertComplete();Console.WriteLine("PASS actual pending native TINT cancellation, quarantine, addressed clear and immediate recovery; typed nonfinite/enum zero-IO probes");
    }
}
