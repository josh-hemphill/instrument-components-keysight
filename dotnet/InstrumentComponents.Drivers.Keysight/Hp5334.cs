using System.Collections.Frozen;
using System.Globalization;
using InstrumentComponents.Drivers;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Scpi;
using InstrumentComponents.Scpi.Procedural;

namespace InstrumentComponents.Drivers.Keysight;

public enum Hp5334Model { Hp5334A, Hp5334B }
/// <summary>Application commissioning evidence, never inferred through probing.</summary>
public enum Hp5334Commissioning { Unknown, Ciil, NativeInternalGatingConfirmed }

/// <summary>Native HP counter factory. Open sends no commands. See spec/legacy/HP5334A.md and HP5334B.md.</summary>
public sealed class Hp5334Factory : IDriverFactory, IScpiFactoryInspection
{
    private readonly Hp5334Model _model;
    private readonly IScpiConnector _connector;
    private readonly IAsyncScpiConnector? _native;
    internal static readonly FrozenSet<Operation> Supported = new[] {
        Operation.CatalogCounterSelectChannel, Operation.CatalogCounterMeasureFrequency,
        Operation.CatalogCounterMeasurePeriod, Operation.CatalogCounterSetGateTime,
        Operation.CatalogReset, Operation.Reset, Operation.CatalogCounterMeasureTimeInterval, Operation.CatalogCounterConfigureInput
    }.ToFrozenSet();

    public Hp5334Factory(Hp5334Model model, Hp5334Commissioning commissioning,
        IScpiConnector connector, IAsyncScpiConnector? nativeConnector = null)
    {
        if (!Enum.IsDefined(model) || commissioning != Hp5334Commissioning.NativeInternalGatingConfirmed)
            throw Invalid("Confirm native language, internal gating and exclusive REMOTE commissioning before registration");
        ArgumentNullException.ThrowIfNull(connector);
        _model = model;
        _connector = connector;
        _native = nativeConnector;
    }

    public string Model => _model == Hp5334Model.Hp5334A ? "5334A" : "5334B";
    public string DriverId => _model == Hp5334Model.Hp5334A ? "keysight.hp5334a" : "keysight.hp5334b";
    public DriverDescriptor Descriptor => new(DriverId, DriverContract.Major,
        new[] { "HP", "Hewlett-Packard" }.Select(m => new ExactIdentityRule("hpib", m, Model)), Supported);
    public IReadOnlySet<ExecutionMode> ExecutionModes => (_native is null
        ? new[] { ExecutionMode.Sync, ExecutionMode.WorkerAsync }
        : new[] { ExecutionMode.Sync, ExecutionMode.WorkerAsync, ExecutionMode.NativeAsync }).ToFrozenSet();

    private static DriverException Invalid(string message) => new(DriverErrorKind.InvalidArgument, message);
    private static void Validate(DriverOpenContext context)
    {
        if (!context.Candidate.Endpoint.Scheme.Trim().Equals("hpib", StringComparison.OrdinalIgnoreCase)
            || string.IsNullOrWhiteSpace(context.Candidate.Endpoint.Address))
            throw Invalid("HP counter requires a nonempty hpib endpoint");
        if (context.RequiredOperations is { } required && !required.IsSubsetOf(Supported))
            throw new DriverException(DriverErrorKind.UnsupportedOperation, "Required operation unavailable for HP counter");
        if (!Enum.IsDefined(context.Ownership)) throw Invalid("Unknown connection ownership");
    }

    public IReadOnlySet<Operation> InspectOperations(DriverOpenContext context, MessageCapabilities declared)
    {
        Validate(context);
        return MessageOperationInspection.Inspect(new Core(_model), declared, context.RequiredOperations);
    }
    public IDeviceBackend Open(DriverOpenContext context)
    {
        Validate(context);
        return new MessageDevice(new Core(_model),_connector.Open(context),context.Ownership);
    }

    public async ValueTask<IAsyncDeviceBackend> OpenNativeAsync(DriverOpenContext context, CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();
        Validate(context);
        if (_native is null) throw new DriverException(DriverErrorKind.UnsupportedExecutionMode, "Native connector not configured");
        var io = await _native.OpenAsync(context, cancellationToken).ConfigureAwait(false);
        return new AsyncMessageDevice(new Core(_model),io,context.Ownership);
    }


    private sealed class Core(Hp5334Model model):IMessageEngine {
        private uint _channel=1;private double? _gate;private bool _common;private readonly Dictionary<uint,CounterConfigureInputRequest> _inputs=[];
        public IReadOnlySet<Operation> Operations=>Supported;
        public bool CanRecover=>false;
        public MessageCapabilities Requirements(CatalogOperation operation)=>new(256,ExclusiveSession:true,StatusByte:operation==CatalogOperation.CounterConfigureInput||_inputs.Count!=0&&operation is(CatalogOperation.CounterMeasureTimeInterval or CatalogOperation.CounterMeasureFrequency or CatalogOperation.CounterMeasurePeriod));
        private void Input(CounterConfigureInputRequest p){if(p.Channel is not(1 or 2)||p.Attenuation is not(1 or 10)||p.LowPassEnabled&&(p.Channel!=1)||!double.IsFinite(p.LevelVolts)||p.Attenuation==10&&p.LevelVolts!=0||Math.Abs(p.LevelVolts)>5.1||p.LevelVolts!=Math.Round(p.LevelVolts*50)/50)throw Invalid("Own-model trigger grid/conditioning required");}
        public IReadOnlyList<MessageStep> Prepare(CatalogRequest request){
            switch(request){case CounterSelectChannelRequest p:if(p.Channel is not(1 or 2))throw Invalid("Channels A/B only");return [];case CounterConfigureInputRequest p:Input(p);return [];case CounterSetGateTimeRequest p:if(p.Seconds<.001||p.Seconds>99.999)throw Invalid("Gate .001..99.999s");return [new("GA"+QualifiedScpiFactory.Real12(p.Seconds))];case ResetRequest:return [new("IN")];}
            var ti=request is CounterMeasureTimeIntervalRequest;var common=request is CounterMeasureTimeIntervalRequest{StopChannel:1};
            if(request is CounterMeasureTimeIntervalRequest interval&&(interval.StartChannel!=1||interval.StopChannel is not(1 or 2)))throw Invalid("TINT physical1→1 or1→2");
            var period=request is CounterMeasurePeriodRequest;if(period&&_channel!=1)throw new DriverException(DriverErrorKind.UnsupportedOperation,"Period supports A only");
            if(request is not(CounterMeasureTimeIntervalRequest or CounterMeasureFrequencyRequest or CounterMeasurePeriodRequest))throw new DriverException(DriverErrorKind.UnsupportedOperation,"Outside HP5334 operations");
            if(_inputs.Count is not(0 or 2))throw Invalid("Both manual trigger intents required before global AU0");
            List<MessageStep> steps=[];
            if(_inputs.Count!=0){steps.Add(new("FN"+(ti?5:period?4:_channel).ToString(CultureInfo.InvariantCulture)+",HS0,MD1"));steps.Add(new($"CO{(common?1:0)},AU0,SE0"+(model==Hp5334Model.Hp5334A?",TR1":"")));foreach(var channel in new uint[]{1,2}){var p=_inputs[channel];var path=channel==1?"A":"B";if(!common||channel==1)steps.Add(new(path+"A"+(p.Coupling==SignalCoupling.Ac?1:0)));steps.Add(new(path+"X"+(p.Attenuation==10?1:0)));if(channel==1)steps.Add(new("FI"+(p.LowPassEnabled?1:0)));steps.Add(new(path+"S"+(p.Slope==EdgeSlope.Negative?1:0)));steps.Add(new(path+"T"+p.LevelVolts.ToString("+0.00;-0.00;+0.00",CultureInfo.InvariantCulture)));}
                steps.Add(Status());steps.Add(new("FN13",body=>{var fields=body.Split(',');if(fields.Length!=2)throw new DriverException(DriverErrorKind.Parse,"FN13 split A/B record");for(var i=0;i<2;i++){var prefix=i==0?"A ":"B ";var f=fields[i];var numeric=f.Length>2?f[2..]:"";var parts=numeric.Length>1?numeric[1..].Split('.'):[];if(!f.StartsWith(prefix,StringComparison.Ordinal)||numeric.Length is <3 or >7||numeric[0] is not('+' or '-')||parts.Length!=2||parts[0].Length is <1 or >2||parts[1].Length is <1 or >2||parts.Any(s=>s.Any(c=>!char.IsAsciiDigit(c))))throw new DriverException(DriverErrorKind.Parse,"FN13 exact signed grammar");if(QualifiedScpiFactory.Decimal(f[2..])!=_inputs[(uint)i+1].LevelVolts)throw new DriverException(DriverErrorKind.Device,"FN13 level mismatch");}return null;},MutatesState:true));}
            var function=ti?5:period?4:_channel;var unit=ti||period?Unit.Second:Unit.Hertz;var route=ti||_channel==2||_common||_inputs.Count!=0?$"CO{(common?1:0)},":"";var gate=_gate is {} g?"GA"+QualifiedScpiFactory.Real12(g)+",":"";
            if(_inputs.Count!=0){steps.Add(new($"FN{function},{route}HS0,MD1,WA1,{gate}".TrimEnd(',')));steps.Add(Status());}
            var message=_inputs.Count==0?$"FN{function},{route}HS0,MD1,WA1,{gate}RE":"RE";
            steps.Add(new(message,body=>{var value=Parse(body,unit);if(ti&&value.Status==MeasurementStatus.Valid&&(value.Value< -1e-9||value.Value>1000))throw new DriverException(DriverErrorKind.Device,"TINT outside manual range");return new CatalogReply.Numeric(value);},MutatesState:true));return steps;
        }
        private static MessageStep Status()=>new("",Action:MessageAction.ReadStatus,Duration:TimeSpan.FromSeconds(5),DecodeBytes:b=>{if(b.Length!=1||(b[0]&0x82)!=0)throw new DriverException(DriverErrorKind.Parse,"Invalid HP5334 serial status");if((b[0]&0x3c)!=0)throw new DriverException(DriverErrorKind.Device,"HP5334 native setting error/local/failure/no-oscillator");return null;});
        public void Invalidate(){_channel=1;_gate=null;_common=false;_inputs.Clear();}
        public void Commit(CatalogRequest request){switch(request){case CounterMeasureTimeIntervalRequest p:_common=p.StopChannel==1;break;case CounterMeasureFrequencyRequest or CounterMeasurePeriodRequest:_common=false;break;case ResetRequest:Invalidate();break;case CounterSelectChannelRequest p:_channel=p.Channel;break;case CounterSetGateTimeRequest p:_gate=p.Seconds;break;case CounterConfigureInputRequest p:_inputs[p.Channel]=p;break;}}
    }
    private static Quantity Parse(string body, Unit unit)
    {
        static DriverException Bad() => new(DriverErrorKind.Parse, "Invalid HP5334 native ASCII measurement record");
        if (body == "O+9.99999999999E+99") return new(0, unit, MeasurementStatus.Overload);
        var expected = unit == Unit.Hertz ? 'F' : 'S';
        if (body.Length is < 2 or > 19 || body[0] != expected || body.Any(c => !char.IsAscii(c) || char.IsControl(c))) throw Bad();
        var field = body.AsSpan(1);
        var number = field.TrimStart(' ');
        if (field[0] == ' ' && number.SequenceEqual("0E+00")) return new(0, unit);
        if (body.Length != 19 || number.Length < 6 || number[0] is not ('+' or '-') || !char.IsAsciiDigit(number[1])) throw Bad();
        var exponent = number.Length - 4;
        if (number[exponent] != 'E' || number[exponent + 1] is not ('+' or '-')
            || !Digits(number[(exponent + 2)..])) throw Bad();
        if (exponent != 2 && (exponent < 4 || number[2] != '.' || !Digits(number[3..exponent]))) throw Bad();
        if (!double.TryParse(number, NumberStyles.AllowLeadingSign | NumberStyles.AllowDecimalPoint | NumberStyles.AllowExponent,
            CultureInfo.InvariantCulture, out var value) || !double.IsFinite(value)) throw Bad();
        return new(value, unit);
    }

    private static bool Digits(ReadOnlySpan<char> value)
    {
        foreach (var c in value) if (!char.IsAsciiDigit(c)) return false;
        return true;
    }

}
