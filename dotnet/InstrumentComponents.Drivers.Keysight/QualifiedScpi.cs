using System.Collections.Frozen;
using System.Globalization;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Scpi;

namespace InstrumentComponents.Drivers.Keysight;

public enum QualifiedScpiModel { Agilent34401A, Agilent33120A, Agilent53132A }
public enum QualifiedScpiCommissioning { Unknown, GpibScpiConfirmed, GpibScpiRevision2Confirmed, ContinuousSine50OhmVppOutputChangesAuthorized }
public sealed record QualifiedScpiBinding(Endpoint Endpoint, QualifiedScpiCommissioning Commissioning);

/// <summary>Explicit GPIB commissioning; no probing, reset or output changes during open.</summary>
public sealed class QualifiedScpiFactory : IDriverFactory, IScpiFactoryInspection
{
    /// <summary>Register a commissioned HP/Agilent 33120A for continuous sine at 50 ohms and Vpp.</summary>
    /// <remarks>Configuration writes can change the always-connected output.</remarks>
    public static QualifiedScpiFactory For33120A(IEnumerable<QualifiedScpiBinding> bindings,
        IScpiConnector connector, IAsyncScpiConnector? nativeConnector = null)
        => new(QualifiedScpiModel.Agilent33120A, bindings, connector, nativeConnector);

    private readonly QualifiedScpiModel _model;
    private readonly FrozenSet<(string,string)> _routes;
    private readonly FrozenSet<(string,string)> _revision2;
    private readonly IScpiConnector _connector;
    private readonly IAsyncScpiConnector? _native;
    private static DriverException Error(DriverErrorKind kind,string message)=>new(kind,message);
    private static void EndpointValid(Endpoint endpoint)
    {
        if (endpoint is null || string.IsNullOrWhiteSpace(endpoint.Scheme) || !endpoint.Scheme.Trim().Equals("scpi",StringComparison.OrdinalIgnoreCase)
            || endpoint.Scheme.Any(c=>!char.IsAscii(c)) || string.IsNullOrWhiteSpace(endpoint.Address))
            throw Error(DriverErrorKind.InvalidArgument,"Commissioned nonempty scpi endpoint required");
    }
    public QualifiedScpiFactory(QualifiedScpiModel model,IEnumerable<QualifiedScpiBinding> bindings,IScpiConnector connector,IAsyncScpiConnector? nativeConnector=null)
    {
        ArgumentNullException.ThrowIfNull(bindings);ArgumentNullException.ThrowIfNull(connector);
        if(!Enum.IsDefined(model))throw Error(DriverErrorKind.InvalidArgument,"Unknown model");
        var frozen=bindings.Take(4097).ToArray();
        if(frozen.Length is 0 or >4096)throw Error(DriverErrorKind.InvalidArgument,"Bind1..4096 endpoints");
        var expected=model==QualifiedScpiModel.Agilent33120A?QualifiedScpiCommissioning.ContinuousSine50OhmVppOutputChangesAuthorized:QualifiedScpiCommissioning.GpibScpiConfirmed;
        var routes=new HashSet<(string,string)>();var revision2=new HashSet<(string,string)>();
        foreach(var binding in frozen)
        {
            if(binding is null)throw Error(DriverErrorKind.InvalidArgument,"Null binding");
            EndpointValid(binding.Endpoint);
            if(binding.Commissioning!=expected && !(model==QualifiedScpiModel.Agilent34401A&&binding.Commissioning==QualifiedScpiCommissioning.GpibScpiRevision2Confirmed) || !routes.Add(NativeMessages.Key(binding.Endpoint)))
                throw Error(DriverErrorKind.InvalidArgument,"Explicit matching commissioning and unique endpoints required");
            if(binding.Commissioning==QualifiedScpiCommissioning.GpibScpiRevision2Confirmed)revision2.Add(NativeMessages.Key(binding.Endpoint));
        }
        _model=model;_routes=routes.ToFrozenSet();_revision2=revision2.ToFrozenSet();_connector=connector;_native=nativeConnector;
    }
    private static IReadOnlySet<Operation> Operations(QualifiedScpiModel model)=>(model switch
    {
        QualifiedScpiModel.Agilent34401A=>new[]{Operation.CatalogDmmMeasureVoltageDc,Operation.CatalogDmmMeasureVoltageAc,Operation.CatalogDmmMeasureCurrentDc,Operation.CatalogDmmMeasureCurrentAc,Operation.CatalogDmmMeasureResistance,Operation.CatalogDmmMeasureResistance2Wire,Operation.CatalogDmmMeasureResistance4Wire,Operation.CatalogDmmConfigureVoltageDcIntegration,Operation.CatalogDmmConfigureVoltageAcBandwidth,Operation.CatalogDmmRead,Operation.CatalogDmmFetch,Operation.CatalogDmmInitiate,Operation.CatalogDmmArmImmediate,Operation.CatalogDmmReadNplc,Operation.CatalogDmmReadAcBandwidth,Operation.CatalogDmmSetAutoZero,Operation.CatalogDmmReadAutoZero,Operation.CatalogDmmSetDisplayEnabled,Operation.CatalogDmmReadDisplayEnabled,Operation.CatalogDmmSetMathEnabled,Operation.CatalogDmmReadMathEnabled,Operation.CatalogDmmBeginVoltageDcPolling,Operation.CatalogDmmPollVoltageDc,Operation.CatalogDmmEndVoltageDcPolling,Operation.CatalogAbort,Operation.CatalogAbortAndReset,Operation.CatalogDeviceClear,Operation.CatalogReset,Operation.CatalogClearStatus},
        QualifiedScpiModel.Agilent33120A=>new[]{Operation.CatalogFunctionGeneratorSetFrequency,Operation.CatalogFunctionGeneratorSetAmplitude,Operation.CatalogFunctionGeneratorSetOffset,Operation.CatalogFunctionGeneratorReadFrequency},
        _=>new[]{Operation.CatalogCounterSelectChannel,Operation.CatalogCounterSetGateTime,Operation.CatalogCounterMeasureFrequency,Operation.CatalogCounterMeasurePeriod,Operation.CatalogCounterConfigureInput,Operation.CatalogCounterMeasureTimeInterval,Operation.CatalogCounterSetTimeIntervalStopDelay,Operation.CatalogCounterSetRelativeTriggerLevel,Operation.CatalogReset,Operation.CatalogClearStatus,Operation.CatalogDeviceClear,Operation.CatalogAbort,Operation.CatalogAbortAndReset},
    }).ToFrozenSet();
    public DriverDescriptor Descriptor
    {
        get
        {
            var model=_model switch{QualifiedScpiModel.Agilent34401A=>"34401A",QualifiedScpiModel.Agilent33120A=>"33120A",_=>"53132A"};
            var aliases=_model==QualifiedScpiModel.Agilent33120A?new[]{"HP","HEWLETT-PACKARD","Agilent Technologies"}:new[]{"HP","HEWLETT-PACKARD","Agilent Technologies","Keysight Technologies"};
            return new("keysight."+model.ToLowerInvariant(),DriverContract.Major,aliases.Select(m=>new ExactIdentityRule("scpi",m,model)),Operations(_model));
        }
    }
    public IReadOnlySet<ExecutionMode> ExecutionModes=>NativeMessages.Modes(_native is not null);
    private Core Selected(DriverOpenContext context)
    {
        EndpointValid(context.Candidate.Endpoint);
        if(!Enum.IsDefined(context.Ownership))throw Error(DriverErrorKind.InvalidArgument,"Unknown ownership");
        if(!_routes.Contains(NativeMessages.Key(context.Candidate.Endpoint)))throw Error(DriverErrorKind.InvalidArgument,"Unbound commissioned endpoint");
        if(context.RequiredOperations is{} required&&!required.IsSubsetOf(Operations(_model)))throw Error(DriverErrorKind.UnsupportedOperation,"Required operation unavailable");
        return new(_model,_revision2.Contains(NativeMessages.Key(context.Candidate.Endpoint)));
    }
    public IReadOnlySet<Operation> InspectOperations(DriverOpenContext context, MessageCapabilities declared)
    {
        return MessageOperationInspection.Inspect(Selected(context), declared, context.RequiredOperations);
    }
    public IDeviceBackend Open(DriverOpenContext context)
    {
        var core=Selected(context);return new MessageDevice(core,_connector.Open(context),context.Ownership);
    }
    public async ValueTask<IAsyncDeviceBackend> OpenNativeAsync(DriverOpenContext context,CancellationToken cancellationToken=default)
    {
        cancellationToken.ThrowIfCancellationRequested();var core=Selected(context);
        var connector=_native??throw Error(DriverErrorKind.UnsupportedExecutionMode,"Native connector not configured");
        return new AsyncMessageDevice(core,await connector.OpenAsync(context,cancellationToken).ConfigureAwait(false),context.Ownership);
    }
    internal static string Real12(double value)
    {
        // Standard E11, matching the previously qualified native-counter algorithm.
        var text=value.ToString("E11",CultureInfo.InvariantCulture);var marker=text.IndexOf('E');
        var exponent=int.Parse(text.AsSpan(marker+1),CultureInfo.InvariantCulture);
        return text[..(marker+1)]+(exponent<0?"-":"+")+Math.Abs(exponent).ToString("00",CultureInfo.InvariantCulture);
    }
    internal static double Decimal(string body)
    {
        var i=0;if(body.Length>0&&body[0] is '+' or '-')i++;
        var start=i;while(i<body.Length&&char.IsAsciiDigit(body[i]))i++;
        if(i==start)throw Error(DriverErrorKind.Parse,"Expected decimal digits");
        if(i<body.Length&&body[i]=='.')
        {
            i++;start=i;while(i<body.Length&&char.IsAsciiDigit(body[i]))i++;
            if(i==start)throw Error(DriverErrorKind.Parse,"Fraction digits required");
        }
        if(i<body.Length&&body[i] is 'E' or 'e')
        {
            i++;if(i<body.Length&&body[i] is '+' or '-')i++;
            start=i;while(i<body.Length&&char.IsAsciiDigit(body[i]))i++;
            if(i==start)throw Error(DriverErrorKind.Parse,"Exponent digits required");
        }
        if(i!=body.Length||!double.TryParse(body,NumberStyles.AllowLeadingSign|NumberStyles.AllowDecimalPoint|NumberStyles.AllowExponent,CultureInfo.InvariantCulture,out var value)||!double.IsFinite(value))
            throw Error(DriverErrorKind.Parse,"Unexpected or nonfinite scalar");
        var mantissa=body.AsSpan(0,body.IndexOfAny(['E','e']) is var exponent && exponent>=0 ? exponent : body.Length);
        if(value==0 && mantissa.IndexOfAnyInRange('1','9')>=0)throw Error(DriverErrorKind.Parse,"Nonzero scalar underflow");
        return value;
    }
    internal static double Bounded(string body)
    {
        var value=Decimal(body);if(Math.Abs(value)>=1e30)throw Error(DriverErrorKind.Parse,"Implausible scalar");return value;
    }
    private static bool Within(double value,double min,double max)=>double.IsFinite(value)&&value>=min&&value<=max;
    private static bool Pair(double vpp,double offset)=>Math.Abs(offset)+vpp/2<=5&&Math.Abs(offset)<=2*vpp;
    private static uint GateTicks(double seconds)
    {
        if(Within(seconds,.001,1000))
        {
            var ticks=(uint)Math.Round(seconds*100000,MidpointRounding.AwayFromZero);
            if(seconds==ticks/100000.0&&(ticks<10000||ticks%100==0))return ticks;
        }
        throw Error(DriverErrorKind.InvalidArgument,"Gate requires 10-us steps below 100 ms and 1-ms steps from 100 ms to 1000 s");
    }
    private static string GateText(uint ticks)=>(ticks/100000).ToString(CultureInfo.InvariantCulture)+"."+(ticks%100==0?(ticks%100000/100).ToString("000",CultureInfo.InvariantCulture):(ticks%100000).ToString("00000",CultureInfo.InvariantCulture));
    private static uint IntervalTicks(double seconds) { if(seconds>10)throw Error(DriverErrorKind.InvalidArgument,"TINT stop holdoff must be 1 ms..10 s");return GateTicks(seconds); }
    private sealed class Core(QualifiedScpiModel model,bool revision2):IMessageEngine
    {
        private uint _channel=1,_gateTicks=10000;
        private uint? _intervalStopTicks;
        private Unit? _dmmUnit;private CatalogRequest? _dmmConfiguration;
        private bool _pending,_continuous,_fastPoll;
        private readonly Dictionary<uint,double> _relative=[];
        private readonly Dictionary<uint,CounterConfigureInputRequest> _inputs=[];
        public void Invalidate(){_dmmUnit=null;_dmmConfiguration=null;_pending=_continuous=_fastPoll=false;_relative.Clear();_inputs.Clear();_channel=1;_gateTicks=10000;_intervalStopTicks=null;}
        public bool IsRecovery(CatalogRequest request)=>request is DeviceClearRequest or AbortAndResetRequest;
        public MessageCapabilities Requirements(CatalogOperation operation)=>new(operation==CatalogOperation.DeviceClear||model==QualifiedScpiModel.Agilent34401A&&operation==CatalogOperation.Abort?0:256,ExclusiveSession:model==QualifiedScpiModel.Agilent53132A||model==QualifiedScpiModel.Agilent34401A&&operation is(CatalogOperation.DmmConfigureVoltageDcIntegration or CatalogOperation.DmmConfigureVoltageAcBandwidth or CatalogOperation.DmmRead or CatalogOperation.DmmFetch or CatalogOperation.DmmInitiate or CatalogOperation.DmmArmImmediate or CatalogOperation.DmmBeginVoltageDcPolling or CatalogOperation.DmmPollVoltageDc or CatalogOperation.DmmEndVoltageDcPolling or CatalogOperation.DmmSetAutoZero or CatalogOperation.DmmSetMathEnabled or CatalogOperation.DmmSetDisplayEnabled),AddressedClear:operation is CatalogOperation.DeviceClear or CatalogOperation.AbortAndReset||model==QualifiedScpiModel.Agilent34401A&&operation is(CatalogOperation.Abort or CatalogOperation.DmmArmImmediate));
        private static MessageStep DeviceClear()=>new("",Action:InstrumentComponents.Scpi.Procedural.MessageAction.DeviceClear);
        private static MessageStep Errors()=>new(":SYST:ERR?",body=>{var comma=body.IndexOf(',');if(comma<1||comma+2>=body.Length||body[comma+1]!='"'||body[^1]!='"')throw Parse();var code=Decimal(body[..comma]);if(code!=0)throw Device();return null;});
        private static void Input(CounterConfigureInputRequest input) {
            if(input.Channel is not(1 or 2)||input.Attenuation is not(1 or 10))throw Error(DriverErrorKind.InvalidArgument,"Input1/2 and attenuation1/10 required");
            var ticks=200/input.Attenuation;var maximum=5.125*input.Attenuation;
            if(!Within(input.LevelVolts,-maximum,maximum)||input.LevelVolts!=Math.Round(input.LevelVolts*ticks)/ticks)throw Error(DriverErrorKind.InvalidArgument,"Trigger center outside attenuator range/grid");
        }
        private static IEnumerable<MessageStep> Conditioning(CounterConfigureInputRequest input) {
            var n=input.Channel.ToString(CultureInfo.InvariantCulture);var attenuation=input.Attenuation.ToString(CultureInfo.InvariantCulture);
            return [new(":INP"+n+":ATT "+attenuation),new(":INP"+n+":COUP "+(input.Coupling==SignalCoupling.Ac?"AC":"DC")),new(":INP"+n+":FILT:STAT "+(input.LowPassEnabled?"ON":"OFF")),new(":SENS:EVEN"+n+":SLOP "+(input.Slope==EdgeSlope.Positive?"POS":"NEG")),new(":SENS:EVEN"+n+":LEV:ABS "+Real12(input.LevelVolts)+"V"),ExactNumber(":INP"+n+":ATT?",input.Attenuation),ExactText(":INP"+n+":COUP?",input.Coupling==SignalCoupling.Ac?"AC":"DC"),ExactNumber(":INP"+n+":FILT:STAT?",input.LowPassEnabled?1:0),ExactText(":SENS:EVEN"+n+":SLOP?",input.Slope==EdgeSlope.Positive?"POS":"NEG"),ExactNumber(":SENS:EVEN"+n+":LEV:ABS:AUTO?",0),ExactNumber(":SENS:EVEN"+n+":LEV:ABS?",input.LevelVolts),ExactNumber(":INP"+n+":FILT:LPAS:FREQ?",100000),Errors()];
        }
        private IEnumerable<MessageStep> InputSteps(uint n,bool commonStop){
            var relative=_relative.TryGetValue(n,out var percent);
            var steps=_inputs.TryGetValue(n,out var input)?Conditioning(input).Where(step=>!(commonStop&&step.Message.StartsWith(":INP2",StringComparison.Ordinal))&&!(relative&&step.Message.Contains(":LEV:ABS",StringComparison.Ordinal))).ToList():[];
            if(relative)steps.AddRange([new($":SENS:EVEN{n}:LEV:ABS:AUTO OFF"),new($":SENS:EVEN{n}:LEV:REL {percent.ToString(CultureInfo.InvariantCulture)}PCT"),new($":SENS:EVEN{n}:LEV:ABS:AUTO ON"),ExactNumber($":SENS:EVEN{n}:LEV:REL?",percent),ExactNumber($":SENS:EVEN{n}:LEV:ABS:AUTO?",1)]);
            return steps;
        }
        private static MessageStep ExactBoolean(string command,bool expected)=>new(command,b=>b is not("0" or "1")?throw Parse():(b=="1")==expected?null:throw Device());
        private static MessageStep AdmissionZero(string command)=>new(command,b=>b switch {"0"=>null,"1"=>throw Error(DriverErrorKind.InvalidArgument,"Disable autozero/math before exclusive voltage polling"),_=>throw Parse()});
        private static MessageStep ExactNumber(string command,double expected)=>new(command,b=>Decimal(b)==expected?null:throw Device());
        private static MessageStep ExactText(string command,string expected)=>new(command,b=>(b==expected||expected=="\"VOLT\""&&b=="\"VOLT:DC\"")?null:throw Device());
        private static MessageStep CounterIdle()=>new(":STAT:OPER:COND?",b=>{var v=Decimal(b);if(v<0||v>65535||v!=Math.Truncate(v))throw Parse();if(((ushort)v&16)!=0)throw Device();return null;});
        private IEnumerable<MessageStep> ResetGuards()=>model==QualifiedScpiModel.Agilent34401A?[ExactText(":FUNC?","\"VOLT\""),ExactText(":TRIG:SOUR?","IMM"),ExactNumber(":TRIG:COUN?",1)]:[ExactNumber(":INIT:CONT?",0),ExactText(":FORM?","ASC"),CounterIdle()];
        private List<MessageStep> DmmGuards(){var(root,range,value,setting,function)=_dmmConfiguration switch{DmmConfigureVoltageDcIntegrationRequest p=>(":VOLT:DC",p.Range,p.Nplc,":VOLT:DC:NPLC?","\"VOLT\""),DmmConfigureVoltageAcBandwidthRequest p=>(":VOLT:AC",p.Range,p.MinimumBandwidthHz,":DET:BAND?","\"VOLT:AC\""),_=>throw BadConfiguration()};List<MessageStep> steps=[ExactText(":FUNC?",function),ExactNumber(root+":RANG:AUTO?",range is null?1:0),ExactNumber(setting,value)];if(range is {} r){var buckets=root==":VOLT:DC"?new[]{.1,1,10,100,1000}:new[]{.1,1,10,100,750};steps.Add(ExactNumber(root+":RANG?",buckets.First(v=>v>=r)));}steps.Add(AdmissionZero(":CALC:STAT?"));return steps;}
        private static DriverException BadConfiguration()=>Error(DriverErrorKind.InvalidArgument,"Configure DMM before split-phase operation");
        private List<MessageStep> FiniteDmm() {
            List<MessageStep> steps=[];
            if(revision2)steps.Add(new(":DATA:FEED RDG_STORE,\"CALC\""));
            steps.AddRange([new(":SAMP:COUN 1"),new(":TRIG:SOUR IMM"),new(":TRIG:COUN 1"),ExactNumber(":SAMP:COUN?",1),ExactText(":TRIG:SOUR?","IMM"),ExactNumber(":TRIG:COUN?",1),Errors()]);return steps;
        }

        public IReadOnlySet<Operation> Operations=>QualifiedScpiFactory.Operations(model);
        private static DriverException Parse()=>Error(DriverErrorKind.Parse,"Unexpected scalar grammar");
        private static DriverException Device()=>Error(DriverErrorKind.Device,"Device setting/result outside commissioned contract");
        private static CatalogReply Numeric(double value,Unit unit)=>new CatalogReply.Numeric(new(value,unit,MeasurementStatus.Valid));
        private static CatalogReply? Token(string body,string expected,params string[] known)
        {
            if(body==expected)return null;if(known.Contains(body,StringComparer.Ordinal))throw Device();throw Parse();
        }
        private static List<MessageStep> Guards()=>[
            new(":FUNC:SHAP?",b=>Token(b,"SIN","SQU","TRI","RAMP","NOIS","DC","USER")),
            new(":OUTP:LOAD?",b=>{var v=Decimal(b);if(v==9.9e37)throw Device();if(Math.Abs(v)>=1e30||v<=0)throw Parse();if(v!=50)throw Device();return null;}),
            new(":VOLT:UNIT?",b=>Token(b,"VPP","VRMS","DBM")),
            ..new[]{":AM:STAT?",":FM:STAT?",":BM:STAT?",":FSK:STAT?",":SWE:STAT?"}.Select(s=>new MessageStep(s,b=>Token(b,"0","1")))];
        public IReadOnlyList<MessageStep> Prepare(CatalogRequest request)
        {
            if(!Operations.Contains(request.Operation.Runtime()))throw Error(DriverErrorKind.UnsupportedOperation,"Operation outside qualified subset");
            if(model is QualifiedScpiModel.Agilent34401A or QualifiedScpiModel.Agilent53132A) {
                if(request is DeviceClearRequest or AbortAndResetRequest||model==QualifiedScpiModel.Agilent34401A&&request is AbortRequest)
                    return request is AbortAndResetRequest?[DeviceClear(),new("*RST"),..ResetGuards()]:[DeviceClear()];
                if(model==QualifiedScpiModel.Agilent34401A&&(_continuous||_pending)&&request is not DmmFetchRequest)throw Error(DriverErrorKind.InvalidArgument,"Abort active acquisition before changing settings or reading");
                if(model==QualifiedScpiModel.Agilent34401A&&_fastPoll&&request is ClearStatusRequest)throw Error(DriverErrorKind.InvalidArgument,"End exclusive DC polling before clearing status");
                if(request is ClearStatusRequest)return [new("*CLS")];
                if(request is ResetRequest)return [new("*RST"),..ResetGuards()];
            }
            if(model==QualifiedScpiModel.Agilent34401A) {
                if(_fastPoll&&request is not(DmmPollVoltageDcRequest or DmmEndVoltageDcPollingRequest))throw Error(DriverErrorKind.InvalidArgument,"End exclusive DC polling before other operations");
                if(request is DmmPollVoltageDcRequest){if(!_fastPoll)throw BadConfiguration();return [new(":READ?",b=>Dmm(b,Unit.Volt),MutatesState:true)];}
                if(request is DmmEndVoltageDcPollingRequest)return [];
                if(request is DmmBeginVoltageDcPollingRequest begin){if(!begin.ExclusiveControl||!begin.ZeroTriggerDelay||_dmmConfiguration is not DmmConfigureVoltageDcIntegrationRequest{Range:not null})throw BadConfiguration();return [..DmmGuards(),AdmissionZero(":ZERO:AUTO?"),Errors(),new(":TRIG:DEL:AUTO OFF"),new(":TRIG:DEL 0"),..FiniteDmm(),ExactBoolean(":TRIG:DEL:AUTO?",false),ExactNumber(":TRIG:DEL?",0),Errors()];}
                if(request is DmmSetAutoZeroRequest zero)return [new(":FUNC?",b=>b is "\"VOLT\"" or "\"VOLT:DC\"" or "\"CURR\"" or "\"CURR:DC\"" or "\"RES\""?null:b is "\"VOLT:AC\"" or "\"CURR:AC\"" or "\"FRES\"" or "\"FREQ\"" or "\"PER\"" or "\"CONT\"" or "\"DIOD\"" or "\"VOLT:DC:RAT\""?throw Error(DriverErrorKind.InvalidArgument,"Autozero selectable only for DC voltage/current and two-wire resistance"):throw Parse()),new(":ZERO:AUTO "+zero.Mode.ToString().ToUpperInvariant()),ExactBoolean(":ZERO:AUTO?",zero.Mode==AutoZeroMode.On),Errors()];
                if(request is DmmSetDisplayEnabledRequest or DmmSetMathEnabledRequest){var (controlRoot,enabled)=request is DmmSetDisplayEnabledRequest display?(":DISP",display.Enabled):(":CALC:STAT",((DmmSetMathEnabledRequest)request).Enabled);return [new(controlRoot+(enabled?" ON":" OFF")),ExactBoolean(controlRoot+"?",enabled),Errors()];}
                if(request is DmmReadAutoZeroRequest or DmmReadDisplayEnabledRequest or DmmReadMathEnabledRequest)return [new(request is DmmReadAutoZeroRequest?":ZERO:AUTO?":request is DmmReadDisplayEnabledRequest?":DISP?":":CALC:STAT?",b=>b switch {"0"=>new CatalogReply.State(false),"1"=>new CatalogReply.State(true),_=>throw Parse()})];
                if(_continuous)throw Error(DriverErrorKind.InvalidArgument,"Continuous arm has no scalar FETCH/READ stream");
                if(request is DmmConfigureVoltageDcIntegrationRequest dc) {
                    if(dc.Range is {} r&&!Within(r,double.Epsilon,1000)||!new[]{.02,.2,1,10,100}.Contains(dc.Nplc))throw Error(DriverErrorKind.InvalidArgument,"Invalid DC range/NPLC");
                    List<MessageStep> configured=[new(":CONF:VOLT:DC "+(dc.Range is {} range?Real12(new[]{.1,1,10,100,1000}.First(v=>v>=range)):"DEF")+",DEF"),new(":VOLT:DC:NPLC "+Real12(dc.Nplc)),ExactText(":FUNC?","\"VOLT\""),ExactNumber(":VOLT:DC:RANG:AUTO?",dc.Range is null?1:0),ExactNumber(":VOLT:DC:NPLC?",dc.Nplc)];if(dc.Range is {} requested)configured.Add(ExactNumber(":VOLT:DC:RANG?",new[]{.1,1,10,100,1000}.First(v=>v>=requested)));configured.Add(Errors());return configured;
                }
                if(request is DmmConfigureVoltageAcBandwidthRequest ac) {
                    if(ac.Range is {} r&&!Within(r,double.Epsilon,750)||!new[]{3.0,20,200}.Contains(ac.MinimumBandwidthHz))throw Error(DriverErrorKind.InvalidArgument,"Invalid AC range/minimum bandwidth");
                    List<MessageStep> configured=[new(":CONF:VOLT:AC "+(ac.Range is {} range?Real12(new[]{.1,1,10,100,750}.First(v=>v>=range)):"DEF")+",DEF"),new(":DET:BAND "+Real12(ac.MinimumBandwidthHz)),ExactText(":FUNC?","\"VOLT:AC\""),ExactNumber(":VOLT:AC:RANG:AUTO?",ac.Range is null?1:0),new(":DET:BAND?",b=>Bounded(b)==ac.MinimumBandwidthHz?null:throw Device())];if(ac.Range is {} requested)configured.Add(ExactNumber(":VOLT:AC:RANG?",new[]{.1,1,10,100,750}.First(v=>v>=requested)));configured.Add(Errors());return configured;
                }
                if(request is DmmReadNplcRequest)return [new(":VOLT:DC:NPLC?",b=>{var n=Bounded(b);if(!new[]{.02,.2,1,10,100}.Contains(n))throw Device();return Numeric(n,Unit.PowerLineCycle);})];
                if(request is DmmReadAcBandwidthRequest)return [new(":DET:BAND?",b=>{var n=Bounded(b);if(!new[]{3.0,20,200}.Contains(n))throw Device();return Numeric(n,Unit.Hertz);})];
                if(request is DmmArmImmediateRequest arm||request is DmmInitiateRequest) {
                    if(_dmmUnit is null)throw Error(DriverErrorKind.InvalidArgument,"Configure function before arming");
                    var continuous=request is DmmArmImmediateRequest{Continuous:true};
                    if(continuous) {if(!revision2)throw Error(DriverErrorKind.UnsupportedOperation,"Non-storage arming requires commissioned measurement firmware revision2+");return [..DmmGuards(),new(":DATA:FEED RDG_STORE,\"\""),new(":SAMP:COUN 1"),new(":TRIG:SOUR IMM"),new(":TRIG:COUN INF"),ExactText(":DATA:FEED?","\"\""),ExactNumber(":SAMP:COUN?",1),ExactText(":TRIG:SOUR?","IMM"),ExactNumber(":TRIG:COUN?",9.9e37),Errors(),new(":INIT")];}
                    var steps=DmmGuards();steps.AddRange(FiniteDmm());steps.Add(new(":INIT"));return steps;
                }
                if(request is DmmReadRequest or DmmFetchRequest) {
                    var unit=_dmmUnit??throw Error(DriverErrorKind.InvalidArgument,"Configure function before reading");
                    if(request is DmmFetchRequest) {if(!_pending)throw Error(DriverErrorKind.InvalidArgument,"No finite initiated acquisition");return [ExactNumber("*OPC?",1),..DmmGuards(),new(":FETC?",b=>Dmm(b,unit),MutatesState:true)];}
                    var steps=DmmGuards();steps.AddRange(FiniteDmm());steps.Add(new(":READ?",b=>Dmm(b,unit),MutatesState:true));return steps;
                }
                var(root,oneShotRange,max,oneShotUnit)=request switch {
                    DmmMeasureVoltageDcRequest p=>(":MEAS:VOLT:DC?",p.Range,1000.0,Unit.Volt),DmmMeasureVoltageAcRequest p=>(":MEAS:VOLT:AC?",p.Range,750.0,Unit.Volt),
                    DmmMeasureCurrentDcRequest p=>(":MEAS:CURR:DC?",p.Range,3.0,Unit.Ampere),DmmMeasureCurrentAcRequest p=>(":MEAS:CURR:AC?",p.Range,3.0,Unit.Ampere),
                    DmmMeasureResistanceRequest p=>(":MEAS:RES?",p.Range,1e8,Unit.Ohm),DmmMeasureResistance2WireRequest p=>(":MEAS:RES?",p.Range,1e8,Unit.Ohm),DmmMeasureResistance4WireRequest p=>(":MEAS:FRES?",p.Range,1e8,Unit.Ohm),
                    _=>throw Error(DriverErrorKind.UnsupportedOperation,"Unsupported DMM method") };
                if(oneShotRange is{} v&&!Within(v,double.Epsilon,max))throw Error(DriverErrorKind.InvalidArgument,"Range outside documented bound");
                return [new(root+" "+(oneShotRange is{} value?Real12(value):"DEF")+",DEF",b=>Dmm(b,oneShotUnit),MutatesState:true)];
            }
            if(model==QualifiedScpiModel.Agilent53132A) {
                if(request is CounterSetRelativeTriggerLevelRequest relative){if(relative.Event is not(1 or 2)||!Within(relative.Percent,0,100)||relative.Percent%10!=0)throw Error(DriverErrorKind.InvalidArgument,"Events1/2 and10-percent grid required");return [];}
                if(request is CounterConfigureInputRequest input){Input(input);return [];}
                if(request is CounterSelectChannelRequest channel){if(channel.Channel is not(1 or 2))throw Error(DriverErrorKind.InvalidArgument,"Only channels1/2");return [];}
                if(request is CounterSetGateTimeRequest gate){GateTicks(gate.Seconds);return [];}
                if(request is CounterSetTimeIntervalStopDelayRequest delay){if(delay.Seconds is {} seconds)IntervalTicks(seconds);return [];}
                if(request is AbortRequest)return [ExactNumber(":INIT:CONT?",0),new(":ABOR"),ExactNumber(":INIT:CONT?",0),CounterIdle(),Errors()];
                if(request is CounterMeasureTimeIntervalRequest ti) {
                    if(ti.StartChannel!=1||ti.StopChannel is not(1 or 2))throw Error(DriverErrorKind.InvalidArgument,"TINT supports physical1-to1/common or1-to2/separate");
                    var common=ti.StopChannel==1;
                    if(common&&_inputs.TryGetValue(2,out var stop)&&!_relative.ContainsKey(2)){var established=_inputs.TryGetValue(1,out var start);var att=established?start!.Attenuation:1;if(established)Input(stop with {Attenuation=att});}
                    List<MessageStep> steps=[new(":CONF:TINT (@1),(@2)"),new(":SENS:EVEN2:FEED \""+(common?"INP1":"INP2")+"\""),ExactText(":SENS:EVEN2:FEED?",common?"\"INP\"":"\"INP2\"")];
                    if(common&&!_inputs.ContainsKey(1)&&!_relative.ContainsKey(2)&&_inputs.TryGetValue(2,out var routed))steps.Insert(0,new(":INP1:ATT?",b=>{var att=Decimal(b);if(att is not(1 or 10))throw Parse();Input(routed with {Attenuation=att});return null;}));
                    foreach(var n in new uint[]{1,2})steps.AddRange(InputSteps(n,common&&n==2));
                    steps.Add(new(":SENS:TINT:ARM:STAR:SOUR IMM"));
                    steps.Add(new(":SENS:TINT:ARM:STOP:SOUR "+(_intervalStopTicks is null?"IMM":"TIM")));
                    if(_intervalStopTicks is {} ticks)steps.Add(new(":SENS:TINT:ARM:STOP:TIM "+GateText(ticks)));
                    steps.Add(ExactText(":SENS:TINT:ARM:STAR:SOUR?","IMM"));
                    steps.Add(ExactText(":SENS:TINT:ARM:STOP:SOUR?",_intervalStopTicks is null?"IMM":"TIM"));
                    if(_intervalStopTicks is {} timer)steps.Add(ExactNumber(":SENS:TINT:ARM:STOP:TIM?",timer/100000.0));
                    steps.AddRange([new(":FORM ASC"),ExactText(":FORM?","ASC"),Errors(),new(":READ:TINT?",b=>Counter(b,Unit.Second,true),MutatesState:true)]);return steps;
                }
                var(function,unit)=request is CounterMeasureFrequencyRequest?("FREQ",Unit.Hertz):("PER",Unit.Second);
                List<MessageStep> actions=[new(":CONF:"+function+" DEF,DEF,(@"+_channel.ToString(CultureInfo.InvariantCulture)+")")];
                actions.AddRange(InputSteps(_channel,false));
                actions.AddRange([new(":SENS:FREQ:ARM:STAR:SOUR IMM"),new(":SENS:FREQ:ARM:STOP:SOUR TIM"),new(":SENS:FREQ:ARM:STOP:TIM "+GateText(_gateTicks)),ExactText(":SENS:FREQ:ARM:STAR:SOUR?","IMM"),ExactText(":SENS:FREQ:ARM:STOP:SOUR?","TIM"),ExactNumber(":SENS:FREQ:ARM:STOP:TIM?",_gateTicks/100000.0),new(":FORM ASC"),ExactText(":FORM?","ASC"),Errors(),new(":READ:"+function+"?",b=>Counter(b,unit),MutatesState:true)]);return actions;
            }
            MessageStep[] tail;
            switch(request)
            {
                case FunctionGeneratorSetFrequencyRequest p:
                    if(!Within(p.Hz,.0001,15e6))throw Error(DriverErrorKind.InvalidArgument,"Frequency outside qualified sine range");
                    tail=[new(":FREQ "+Real12(p.Hz))];break;
                case FunctionGeneratorSetAmplitudeRequest p:
                    if(!Within(p.Vpp,.05,10))throw Error(DriverErrorKind.InvalidArgument,"Amplitude outside50Ohm Vpp range");
                    var amplitude=Real12(p.Vpp);var roundedAmplitude=Decimal(amplitude);
                    tail=[new(":VOLT:OFFS?",b=>{var offset=Bounded(b);if(!Within(offset,-4,4))throw Device();if(!Pair(p.Vpp,offset)||!Pair(roundedAmplitude,offset))throw Error(DriverErrorKind.InvalidArgument,"Requested amplitude conflicts with current offset");return null;}),new(":VOLT "+amplitude)];break;
                case FunctionGeneratorSetOffsetRequest p:
                    if(!Within(p.Volts,-4,4))throw Error(DriverErrorKind.InvalidArgument,"Offset outside coupled envelope");
                    var offsetText=Real12(p.Volts);var roundedOffset=Decimal(offsetText);
                    tail=[new(":VOLT?",b=>{var vpp=Bounded(b);if(!Within(vpp,.05,10))throw Device();if(!Pair(vpp,p.Volts)||!Pair(vpp,roundedOffset))throw Error(DriverErrorKind.InvalidArgument,"Requested offset conflicts with current amplitude");return null;}),new(":VOLT:OFFS "+offsetText)];break;
                default:tail=[new(":FREQ?",b=>{var value=Bounded(b);if(!Within(value,.0001,15e6))throw Device();return Numeric(value,Unit.Hertz);})];break;
            }
            var sourceSteps=Guards();sourceSteps.AddRange(tail);return sourceSteps;
        }
        public void Commit(CatalogRequest request) {
            if(request is ResetRequest or DeviceClearRequest or AbortAndResetRequest||model==QualifiedScpiModel.Agilent34401A&&request is AbortRequest) {
                _dmmUnit=null;_dmmConfiguration=null;_pending=_continuous=_fastPoll=false;_relative.Clear();
                if(request is ResetRequest or AbortAndResetRequest){_inputs.Clear();_channel=1;_gateTicks=10000;_intervalStopTicks=null;}return;
            }
            if(model==QualifiedScpiModel.Agilent34401A) {
                if(request is DmmBeginVoltageDcPollingRequest)_fastPoll=true;
                if(request is DmmEndVoltageDcPollingRequest)_fastPoll=false;
                if(request is DmmConfigureVoltageDcIntegrationRequest or DmmConfigureVoltageAcBandwidthRequest){_dmmUnit=Unit.Volt;_dmmConfiguration=request;}
                if(request is DmmArmImmediateRequest arm){_pending=true;_continuous=arm.Continuous;}
                if(request is DmmInitiateRequest)_pending=true;
                if(request is DmmFetchRequest or DmmReadRequest)_pending=false;
                if(request.Operation.ToString().StartsWith("DmmMeasure",StringComparison.Ordinal)){_dmmUnit=null;_dmmConfiguration=null;}
            }
            if(model!=QualifiedScpiModel.Agilent53132A)return;
            if(request is CounterSelectChannelRequest channel)_channel=channel.Channel;
            if(request is CounterSetGateTimeRequest gate)_gateTicks=GateTicks(gate.Seconds);
            if(request is CounterSetTimeIntervalStopDelayRequest delay)_intervalStopTicks=delay.Seconds is {} seconds?IntervalTicks(seconds):null;
            if(request is CounterConfigureInputRequest input){_inputs[input.Channel]=input;_relative.Remove(input.Channel);}
            if(request is CounterSetRelativeTriggerLevelRequest relative)_relative[relative.Event]=relative.Percent;
        }
        private static CatalogReply Dmm(string body,Unit unit)
        {
            if(body.Length!=15||body[0] is not('+' or '-')||!char.IsAsciiDigit(body[1])||body[2]!='.'||body.AsSpan(3,8).IndexOfAnyExceptInRange('0','9')>=0||body[11]!='E'||body[12] is not('+' or '-')||body.AsSpan(13,2).IndexOfAnyExceptInRange('0','9')>=0)throw Parse();
            if(body=="+9.90000000E+37")return new CatalogReply.Numeric(new(0,unit,MeasurementStatus.Overload));
            return Numeric(Bounded(body),unit);
        }
        private static CatalogReply Counter(string body,Unit unit,bool interval=false)
        {
            var split=body.IndexOfAny(['E','e']);if(split<0)throw Parse();
            var exponent=body[(split+1)..].TrimStart('+','-');
            if(exponent.Length is <1 or >3||exponent.Any(c=>!char.IsAsciiDigit(c)))throw Parse();
            var digits=new string(body[..split].Where(char.IsAsciiDigit).ToArray()).TrimStart('0');
            if(digits.Length>15)throw Parse();
            var value=Decimal(body);if(value==9.91e37||(interval?(value < -1e-9||value>100000):unit==Unit.Hertz?(value<.1||value>225e6):(value<4.44e-9||value>10)))throw Device();return Numeric(value,unit);
        }
    }
}
