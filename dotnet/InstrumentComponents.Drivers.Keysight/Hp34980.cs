using System.Collections.Frozen;
using System.Globalization;
using InstrumentComponents.Drivers.Catalog;
using InstrumentComponents.Scpi;

namespace InstrumentComponents.Drivers.Keysight;
public enum Hp34980Module { Unknown, Hp34937A, Hp34922A }
public enum Hp34980Direction { Unknown, Input, Output }
public enum Hp34980Commissioning { Unknown, NoAutonomousActionsConfirmed }
public sealed record Hp34980SwitchChannel(uint Channel,byte Slot,ushort Local,Hp34980Module Module);
public sealed record Hp34980DigitalPort(uint Port,byte Slot,ushort Local,Hp34980Direction Direction);
public sealed record Hp34980CounterChannel(uint Channel,byte Slot,ushort Local);
public sealed record Hp34980ClockModule(uint Module,byte Slot);
public sealed record Hp34980Configuration(Hp34980Commissioning Commissioning,IReadOnlyList<Hp34980SwitchChannel> Switches,IReadOnlyList<Hp34980DigitalPort> Ports,IReadOnlyList<Hp34980ClockModule>? Clocks=null,IReadOnlyList<Hp34980CounterChannel>? Counters=null,bool ChassisOpenAllAuthorized=false,bool ChassisAnalogBusOpenAllAuthorized=false);
public sealed record Hp34980Binding(Endpoint Endpoint,Hp34980Configuration Configuration);

/// <summary>One physical parent resource and lease for all admitted module views.</summary>
public sealed class Hp34980Factory:IDriverFactory, IScpiFactoryInspection
{
    private readonly FrozenDictionary<(string,string),Core> _routes;
    private readonly IScpiConnector _connector;
    private readonly IAsyncScpiConnector? _native;
    private static DriverException Error(DriverErrorKind kind,string message)=>new(kind,message);
    private static void EndpointValid(Endpoint endpoint)
    {
        if(endpoint is null||string.IsNullOrWhiteSpace(endpoint.Scheme)||!endpoint.Scheme.Trim().Equals("scpi",StringComparison.OrdinalIgnoreCase)||endpoint.Scheme.Any(c=>!char.IsAscii(c))||string.IsNullOrWhiteSpace(endpoint.Address))throw Error(DriverErrorKind.InvalidArgument,"Nonempty commissioned scpi endpoint required");
    }
    public Hp34980Factory(IEnumerable<Hp34980Binding> bindings,IScpiConnector connector,IAsyncScpiConnector? nativeConnector=null)
    {
        ArgumentNullException.ThrowIfNull(bindings);ArgumentNullException.ThrowIfNull(connector);
        var copy=bindings.Take(4097).ToArray();if(copy.Length is 0 or >4096)throw Error(DriverErrorKind.InvalidArgument,"Bind1..4096 mainframes");
        var routes=new Dictionary<(string,string),Core>();
        foreach(var binding in copy)
        {
            if(binding is null)throw Error(DriverErrorKind.InvalidArgument,"Null binding");
            EndpointValid(binding.Endpoint);var core=new Core(binding.Configuration);
            if(!routes.TryAdd(NativeMessages.Key(binding.Endpoint),core))throw Error(DriverErrorKind.InvalidArgument,"Duplicate endpoint");
        }
        _routes=routes.ToFrozenDictionary();_connector=connector;_native=nativeConnector;
    }
    public DriverDescriptor Descriptor=>new("keysight.34980a",DriverContract.Major,new[]{"Agilent Technologies","Keysight Technologies"}.Select(m=>new ExactIdentityRule("scpi",m,"34980A")),_routes.Values.SelectMany(c=>c.Operations));
    public IReadOnlySet<ExecutionMode> ExecutionModes=>NativeMessages.Modes(_native is not null);
    private Core Selected(DriverOpenContext context)
    {
        EndpointValid(context.Candidate.Endpoint);
        if(!Enum.IsDefined(context.Ownership))throw Error(DriverErrorKind.InvalidArgument,"Unknown ownership");
        if(!_routes.TryGetValue(NativeMessages.Key(context.Candidate.Endpoint),out var core))throw Error(DriverErrorKind.InvalidArgument,"Unbound mainframe");
        if(context.RequiredOperations is{} required&&!required.IsSubsetOf(core.Operations))throw Error(DriverErrorKind.UnsupportedOperation,"Required operation unavailable on selected mainframe");
        return core.Clone();
    }
    public IReadOnlySet<Operation> InspectOperations(DriverOpenContext context, MessageCapabilities declared)
    {
        return MessageOperationInspection.Inspect(Selected(context), declared, context.RequiredOperations);
    }
    public NumericChannelInventory InspectNumericChannels(DriverOpenContext context, MessageCapabilities declared)
    {
        _ = InspectOperations(context, declared);
        return new(Selected(context).NumericChannelKeys);
    }
    public IDeviceBackend Open(DriverOpenContext context)
    {var core=Selected(context);return new MessageDevice(core,_connector.Open(context),context.Ownership);}
    public async ValueTask<IAsyncDeviceBackend> OpenNativeAsync(DriverOpenContext context,CancellationToken cancellationToken=default)
    {
        cancellationToken.ThrowIfCancellationRequested();var core=Selected(context);var native=_native??throw Error(DriverErrorKind.UnsupportedExecutionMode,"Native connector not configured");
        return new AsyncMessageDevice(core,await native.OpenAsync(context,cancellationToken).ConfigureAwait(false),context.Ownership);
    }
    // Frozen inventory is shared; per-open acquisition intent is independently owned.
    private sealed class Core:IMessageEngine
    {
        private readonly FrozenDictionary<uint,ushort> _switches;
        private readonly FrozenDictionary<uint,byte> _clocks;
        private readonly FrozenDictionary<uint,ushort> _counters;
        private readonly FrozenDictionary<uint,(ushort Address,Hp34980Direction Direction)> _ports;
        public IReadOnlySet<Operation> Operations{get;}
        public IEnumerable<uint> NumericChannelKeys => _switches.Keys;
        private readonly Dictionary<uint,double> _thresholds=[];private readonly HashSet<uint> _totalizing=[];
        private Core(Core source){_switches=source._switches;_clocks=source._clocks;_counters=source._counters;_ports=source._ports;Operations=source.Operations;}
        public Core Clone()=>new(this);
        public void Invalidate(){_thresholds.Clear();_totalizing.Clear();}
        public void Commit(CatalogRequest request){switch(request){case DeviceClearRequest:Invalidate();break;case CounterSetInputThresholdRequest p:_thresholds[p.Channel]=p.Volts;break;case CounterReadTotalizeChannelRequest p:_totalizing.Add(p.Channel);break;case CounterMeasureFrequencyChannelRequest p:_totalizing.Remove(p.Channel);break;case CounterMeasurePeriodChannelRequest p:_totalizing.Remove(p.Channel);break;case CounterMeasurePulseWidthChannelRequest p:_totalizing.Remove(p.Channel);break;case CounterMeasureDutyCycleChannelRequest p:_totalizing.Remove(p.Channel);break;}}
        public MessageCapabilities Requirements(CatalogOperation op)=>new(op==CatalogOperation.DeviceClear?0:256,AddressedClear:op==CatalogOperation.DeviceClear,ExclusiveSession:true);

        private static DriverException Bad()=>Error(DriverErrorKind.InvalidArgument,"Require commissioned valid, unique slot/channel inventory");
        public Core(Hp34980Configuration config)
        {
            if(config is null||config.Commissioning!=Hp34980Commissioning.NoAutonomousActionsConfirmed||config.Switches is null||config.Ports is null)throw Bad();
            var switches=config.Switches.Take(625).ToArray();var ports=config.Ports.Take(65).ToArray();
            if(switches.Length>624||ports.Length>64)throw Bad();
            var paths=new Dictionary<uint,ushort>();var digital=new Dictionary<uint,(ushort,Hp34980Direction)>();var physical=new HashSet<ushort>();var slots=new Dictionary<byte,int>();
            void Slot(byte slot,int kind){if(slots.TryGetValue(slot,out var old)&&old!=kind)throw Bad();slots[slot]=kind;}
            foreach(var channel in switches)
            {
                if(channel is null||channel.Channel==0||channel.Slot is <1 or >8||!(channel.Module switch{Hp34980Module.Hp34937A=>channel.Local is >=1 and <=32,Hp34980Module.Hp34922A=>channel.Local is >=1 and <=70 or >=911 and <=914 or >=921 and <=924,_=>false}))throw Bad();
                Slot(channel.Slot,channel.Module==Hp34980Module.Hp34937A?1:2);
                var address=(ushort)(1000*channel.Slot+channel.Local);
                if(!physical.Add(address)||!paths.TryAdd(channel.Channel,address))throw Bad();
            }
            foreach(var port in ports)
            {
                if(port is null||port.Port==0||port.Slot is <1 or >8||port.Local is not(>=101 and <=104 or >=201 and <=204)||port.Direction is not(Hp34980Direction.Input or Hp34980Direction.Output))throw Bad();
                Slot(port.Slot,3);var address=(ushort)(1000*port.Slot+port.Local);
                if(!physical.Add(address)||!digital.TryAdd(port.Port,(address,port.Direction)))throw Bad();
            }
            var clocks=new Dictionary<uint,byte>();var clockSlots=new HashSet<byte>();
            foreach(var clock in (config.Clocks??[]).Take(9)) {
                if(clock is null||clock.Module==0||clock.Slot is <1 or >8||!clockSlots.Add(clock.Slot)||!clocks.TryAdd(clock.Module,clock.Slot))throw Bad();
                Slot(clock.Slot,3);
            }
            var counterEntries=(config.Counters??[]).Take(17).ToArray();if(counterEntries.Length>16)throw Bad();var counters=new Dictionary<uint,ushort>();
            foreach(var counter in counterEntries) {
                if(counter is null||counter.Channel==0||counter.Slot is <1 or >8||counter.Local is not(301 or 302))throw Bad();Slot(counter.Slot,3);
                var native=(ushort)(1000*counter.Slot+counter.Local);if(!physical.Add(native)||!counters.TryAdd(counter.Channel,native))throw Bad();
            }
            _counters=counters.ToFrozenDictionary();
            if(paths.Count+digital.Count+clocks.Count+counters.Count==0)throw Bad();
            _clocks=clocks.ToFrozenDictionary();
            _switches=paths.ToFrozenDictionary();_ports=digital.ToFrozenDictionary();var ops=new HashSet<Operation>();
            if(paths.Count>0)ops.UnionWith([Operation.CatalogSwitchCloseChannel,Operation.CatalogSwitchOpenChannel,Operation.CatalogSwitchChannelIsClosed,Operation.CatalogSwitchCloseChannels,Operation.CatalogSwitchOpenChannels,Operation.CatalogSwitchChannelsAreClosed]);
            foreach(var(_,direction)in digital.Values)ops.Add(direction==Hp34980Direction.Input?Operation.CatalogDigitalIoReadByte:Operation.CatalogDigitalIoWriteByte);
            if(config.ChassisAnalogBusOpenAllAuthorized&&config.Switches.Any(s=>s.Module==Hp34980Module.Hp34922A))ops.Add(Operation.CatalogSwitchOpenAllAnalogBuses);
            if(config.ChassisOpenAllAuthorized&&paths.Count>0)ops.Add(Operation.CatalogSwitchOpenAll);
            if(clocks.Count>0)ops.UnionWith([Operation.CatalogDigitalIoSetClockFrequency,Operation.CatalogDigitalIoProgramClockFrequency,Operation.CatalogDigitalIoReadClockFrequency,Operation.CatalogDigitalIoSetClockLevel,Operation.CatalogDigitalIoReadClockLevel,Operation.CatalogDigitalIoSetClockEnabled,Operation.CatalogDigitalIoReadClockEnabled]);
            if(counters.Count>0)ops.UnionWith([Operation.CatalogCounterMeasureFrequencyChannel,Operation.CatalogCounterMeasurePeriodChannel,Operation.CatalogCounterMeasurePulseWidthChannel,Operation.CatalogCounterMeasureDutyCycleChannel,Operation.CatalogCounterReadTotalizeChannel,Operation.CatalogCounterSetInputThreshold]);
            ops.Add(Operation.CatalogDeviceClear);ops.Add(Operation.CatalogClearStatus);Operations=ops.ToFrozenSet();
        }
        private static DriverException Parse()=>Error(DriverErrorKind.Parse,"Unexpected mainframe response");
        private static DriverException Device()=>Error(DriverErrorKind.Device,"Mainframe state violates commissioned byte policy");
        private static CatalogReply? Token(string body,string expected,params string[] known)
        {if(body==expected)return null;if(known.Contains(body,StringComparer.Ordinal))throw Device();throw Parse();}
        private static MessageStep Query(string command,ushort address,Func<string,CatalogReply?> decode)=>new(command+" (@"+address.ToString(CultureInfo.InvariantCulture)+")",decode);
        private static uint TotalizeCount(string body,ushort address){
            var parts=body.Split(',');if(parts.Length>9)throw Parse();var count=ExactCount(parts[0]);var i=1;
            static uint Integer(string text){if(text.Length==0||text.Any(c=>!char.IsAsciiDigit(c))||!uint.TryParse(text,NumberStyles.None,CultureInfo.InvariantCulture,out var v))throw Parse();return v;}
            static double Fixed(string text){var p=text.Split('.');if(p.Length!=2||p[0].Length is 0 or >12||p[1].Length is 0 or >9||p.Any(t=>t.Any(c=>!char.IsAsciiDigit(c))))throw Parse();return QualifiedScpiFactory.Decimal(text);}
            if(parts.Length-i>=6&&parts[i].Length==4){var y=Integer(parts[i]);var m=Integer(parts[i+1]);var d=Integer(parts[i+2]);var h=Integer(parts[i+3]);var min=Integer(parts[i+4]);var sec=Fixed(parts[i+5]);if(y is 0 or >9999||m is <1 or >12||d<1||d>DateTime.DaysInMonth((int)y,(int)m)||h>23||min>59||sec<0||sec>=60)throw Parse();i+=6;}
            else if(i<parts.Length&&parts[i].Contains('.')){if(Fixed(parts[i])<0)throw Parse();i++;}
            if(i<parts.Length&&parts[i].Length==4){if(Integer(parts[i])!=address)throw Parse();i++;}
            if(i<parts.Length){if(parts[i] is not("0" or "1" or "2"))throw Parse();i++;}if(i!=parts.Length)throw Parse();return count;
        }
        private static uint ExactCount(string body){var text=body.StartsWith('+')?body[1..]:body;var parts=text.Split('E','e');if(parts.Length>2)throw Parse();var exponent=0;if(parts.Length==2&&(!int.TryParse(parts[1],NumberStyles.AllowLeadingSign,CultureInfo.InvariantCulture,out exponent)||exponent is < -64 or >64))throw Parse();var mantissa=parts[0].Split('.');if(mantissa.Length>2||mantissa[0].Length==0||mantissa.Any(p=>p.Length==0||p.Any(c=>!char.IsAsciiDigit(c))))throw Parse();var digits=string.Concat(mantissa);if(digits.Length>64)throw Parse();var shift=exponent-(mantissa.Length==2?mantissa[1].Length:0);if(shift<0){var n=-shift;if(n>digits.Length){if(digits.Any(c=>c!='0'))throw Parse();return 0;}if(digits[^n..].Any(c=>c!='0'))throw Parse();digits=digits[..^n];}digits=digits.TrimStart('0');if(digits.Length==0)return 0;if(!uint.TryParse(digits,NumberStyles.None,CultureInfo.InvariantCulture,out var value))throw Parse();try{for(var i=0;i<Math.Max(shift,0);i++)value=checked(value*10);}catch(OverflowException){throw Parse();}return value;}
        private static MessageStep Status()=>new("*STB?",body=>{var t=body.StartsWith('+')?body[1..]:body;if(t.Length==0||t.Any(c=>!char.IsAsciiDigit(c))||!byte.TryParse(t,out var status))throw Parse();if((status&4)!=0)throw Error(DriverErrorKind.InvalidArgument,"Mainframe reports queued errors; inspect diagnostics");return null;});
        private static MessageStep Exact(string command,double expected)=>new(command,b=>QualifiedScpiFactory.Decimal(b)==expected?null:throw Device());
        private static MessageStep ExactText(string command,string expected)=>new(command,b=>b==expected?null:throw Device());
        private static MessageStep Inactive(string command)=>new(command,b=>QualifiedScpiFactory.Decimal(b) switch {0=>null,1=>throw Error(DriverErrorKind.InvalidArgument,"Active monitor or simulated ABus forbids chassis open"),_=>throw Error(DriverErrorKind.Parse,"Expected boolean status")});
        public IReadOnlyList<MessageStep> Prepare(CatalogRequest request){if(request is DeviceClearRequest)return[new("",Action:InstrumentComponents.Scpi.Procedural.MessageAction.DeviceClear)];if(request is ClearStatusRequest)return[new("*CLS"),Status()];if(request is SwitchOpenAllAnalogBusesRequest){if(!Operations.Contains(Operation.CatalogSwitchOpenAllAnalogBuses))throw Error(DriverErrorKind.UnsupportedOperation,"Independent chassis ABus authority and eligible mux required");return [Status(),new(":STAT:OPER:COND?",b=>{var n=QualifiedScpiFactory.Decimal(b);if(n<0||n>65535||Math.Truncate(n)!=n)throw Error(DriverErrorKind.Parse,"Invalid operation condition");if(((ushort)n&((1<<4)|(1<<5)|(1<<14)))!=0)throw Error(DriverErrorKind.InvalidArgument,"Active autonomous operation forbids ABus open");return null;}),Inactive(":ROUT:MON:STAT?"),Inactive(":SYST:ABUS:INT:SIM?"),new(":ROUT:OPEN:ABUS ALL"),Exact("*OPC?",1),Status()];}var actions=Plans(request);List<MessageStep> steps=[Status()];if(request is SwitchCloseChannelRequest or SwitchOpenChannelRequest or SwitchChannelIsClosedRequest or SwitchCloseChannelsRequest or SwitchOpenChannelsRequest or SwitchChannelsAreClosedRequest or SwitchOpenAllRequest)steps.Add(Exact(":SYST:ABUS:INT:SIM?",0));foreach(var action in actions){steps.Add(action);if(action.Decode is null&&action.DecodeBytes is null&&action.Message.StartsWith(":ROUT:",StringComparison.Ordinal)){steps.Add(Exact("*OPC?",1));steps.Add(Status());}}steps.Add(Status());return steps;}
        private IReadOnlyList<MessageStep> Plans(CatalogRequest request)
        {
            if(request is CounterMeasureFrequencyChannelRequest or CounterMeasurePeriodChannelRequest or CounterMeasurePulseWidthChannelRequest or CounterMeasureDutyCycleChannelRequest or CounterReadTotalizeChannelRequest or CounterSetInputThresholdRequest) {
                var counter=request switch {CounterMeasureFrequencyChannelRequest p=>p.Channel,CounterMeasurePeriodChannelRequest p=>p.Channel,CounterMeasurePulseWidthChannelRequest p=>p.Channel,CounterMeasureDutyCycleChannelRequest p=>p.Channel,CounterReadTotalizeChannelRequest p=>p.Channel,_=>((CounterSetInputThresholdRequest)request).Channel};
                if(!_counters.TryGetValue(counter,out var native))throw Bad();var address=native.ToString(CultureInfo.InvariantCulture);
                if(request is CounterSetInputThresholdRequest threshold) {var v=threshold.Volts;if(v<0||v>3||v!=Math.Round(v*50)/50)throw Bad();return [new(":COUN:THR:VOLT "+QualifiedScpiFactory.Real12(v)+",(@"+address+")"),Exact(":COUN:THR:VOLT? (@"+address+")",v)];}
                List<MessageStep> actions=[];
                if(request is CounterReadTotalizeChannelRequest total){if(!_totalizing.Contains(counter)){actions.Add(new(":CONF:COUN:TOT READ,(@"+address+")"));if(_thresholds.TryGetValue(counter,out var intentThreshold))actions.Add(new(":COUN:THR:VOLT "+QualifiedScpiFactory.Real12(intentThreshold)+",(@"+address+")"));}var token=total.ResetAfter?"RRES":"READ";actions.AddRange([ExactText(":COUN:FUNC? (@"+address+")","TOT"),Exact(":COUN:THR:VOLT? (@"+address+")",_thresholds.GetValueOrDefault(counter,2.5)),ExactText(":COUN:GATE:SOUR? (@"+address+")","INT"),new(":COUN:TOT:TYPE "+token+",(@"+address+")"),ExactText(":COUN:TOT:TYPE? (@"+address+")",token),Status(),new(":COUN:TOT:DATA? (@"+address+")",body=>new CatalogReply.Count(TotalizeCount(body,native)),MutatesState:true)]);return actions;}
                var(function,gate,unit)=request switch {CounterMeasureFrequencyChannelRequest p=>("FREQ",p.GateSeconds,Unit.Hertz),CounterMeasurePeriodChannelRequest p=>("PER",p.GateSeconds,Unit.Second),CounterMeasurePulseWidthChannelRequest p=>("PWID",p.GateSeconds,Unit.Second),_ =>("DCYC",((CounterMeasureDutyCycleChannelRequest)request).GateSeconds,Unit.Percent)};
                if(gate<1e-7||gate>10||gate!=Math.Round(gate*20000000)/20000000)throw Bad();
                actions.Add(new(":CONF:COUN:"+function+" "+QualifiedScpiFactory.Real12(gate)+",(@"+address+")"));var desired=_thresholds.GetValueOrDefault(counter,2.5);if(desired!=2.5)actions.Add(new(":COUN:THR:VOLT "+QualifiedScpiFactory.Real12(desired)+",(@"+address+")"));actions.AddRange([Exact(":COUN:THR:VOLT? (@"+address+")",desired),ExactText(":COUN:FUNC? (@"+address+")",function),ExactText(":COUN:GATE:SOUR? (@"+address+")","INT"),Exact(":COUN:GATE:TIME? (@"+address+")",gate),Status(),new(":COUN:INIT (@"+address+")")]);actions.Add(new(":COUN:DATA? (@"+address+")",body=>{var value=QualifiedScpiFactory.Decimal(body);if(value==9.91e37||Math.Abs(value)>=1e30||(unit==Unit.Percent?(value<0||value>100):(value<=0||function=="PER"&&value<1e-7||unit==Unit.Hertz&&value>1e7)))throw Device();return new CatalogReply.Numeric(new(value,unit));}));return actions;
            }
            if(request is SwitchOpenAllRequest)return [new(":ROUT:OPEN:ALL ALL")];
            if(request is SwitchCloseChannelsRequest or SwitchOpenChannelsRequest or SwitchChannelsAreClosedRequest) {
                var selection=request switch { SwitchCloseChannelsRequest p=>p.Channels,SwitchOpenChannelsRequest p=>p.Channels,_=>((SwitchChannelsAreClosedRequest)request).Channels };
                var addresses=selection.Channels.Select(c=>_switches.TryGetValue(c,out var a)?a:throw Error(DriverErrorKind.InvalidArgument,"Unbound switch channel")).ToArray();
                var batchSteps=new List<MessageStep>();bool all=true;
                foreach(var chunk in addresses.Chunk(64)) {
                    var list=string.Join(",",chunk.Select(a=>a.ToString(CultureInfo.InvariantCulture)));
                    if(request is SwitchChannelsAreClosedRequest)batchSteps.Add(new(":ROUT:CLOS? (@"+list+")",body=>{var states=body.Split(',');if(states.Length!=chunk.Length||states.Any(v=>v is not("0" or "1")))throw Parse();all&=states.All(v=>v=="1");return new CatalogReply.State(all);}));
                    else batchSteps.Add(new((request is SwitchCloseChannelsRequest?":ROUT:CLOS":":ROUT:OPEN")+" (@"+list+")"));
                }
                return batchSteps;
            }
            if(request.Operation is CatalogOperation.DigitalIoProgramClockFrequency or CatalogOperation.DigitalIoSetClockFrequency or CatalogOperation.DigitalIoReadClockFrequency or CatalogOperation.DigitalIoSetClockLevel or CatalogOperation.DigitalIoReadClockLevel or CatalogOperation.DigitalIoSetClockEnabled or CatalogOperation.DigitalIoReadClockEnabled) {
                var module=request switch {DigitalIoProgramClockFrequencyRequest p=>p.Module,DigitalIoSetClockFrequencyRequest p=>p.Module,DigitalIoReadClockFrequencyRequest p=>p.Module,DigitalIoSetClockLevelRequest p=>p.Module,DigitalIoReadClockLevelRequest p=>p.Module,DigitalIoSetClockEnabledRequest p=>p.Module,_=>((DigitalIoReadClockEnabledRequest)request).Module};
                if(!_clocks.TryGetValue(module,out var slot))throw Error(DriverErrorKind.InvalidArgument,"Unbound 34950A clock module");
                var suffix=slot.ToString(CultureInfo.InvariantCulture);
                MessageStep Read(string field,Unit unit)=>new(":SOUR:MOD:CLOC:"+field+"? "+suffix,body=>{var value=QualifiedScpiFactory.Bounded(body);if(field=="FREQ"?(value<10||value>20e6):(value<1.66||value>5||value!=Math.Round(value*50)/50))throw Parse();return new CatalogReply.Numeric(new(value,unit));});
                if(request is DigitalIoProgramClockFrequencyRequest programmed){if(programmed.Hz<10||programmed.Hz>20e6)throw Bad();return [new(":SOUR:MOD:CLOC:FREQ "+QualifiedScpiFactory.Real12(programmed.Hz)+","+suffix),new(":SOUR:MOD:CLOC:FREQ? "+suffix,b=>{var actual=QualifiedScpiFactory.Decimal(b);if(actual<10||actual>20e6||Math.Abs(actual-programmed.Hz)>programmed.MaximumError)throw Device();return new CatalogReply.Numeric(new(actual,Unit.Hertz));})];}
                if(request is DigitalIoSetClockFrequencyRequest f) {if(f.Hz<10||f.Hz>20e6)throw Bad();return [new(":SOUR:MOD:CLOC:FREQ "+QualifiedScpiFactory.Real12(f.Hz)+","+suffix),Read("FREQ",Unit.Hertz)];}
                if(request is DigitalIoReadClockFrequencyRequest)return [Read("FREQ",Unit.Hertz)];
                if(request is DigitalIoSetClockLevelRequest l) {if(l.Volts<1.66||l.Volts>5||l.Volts!=Math.Round(l.Volts*50)/50)throw Bad();return [new(":SOUR:MOD:CLOC:LEV "+QualifiedScpiFactory.Real12(l.Volts)+","+suffix),Exact(":SOUR:MOD:CLOC:LEV? "+suffix,l.Volts)];}
                if(request is DigitalIoReadClockLevelRequest)return [Read("LEV",Unit.Volt)];
                if(request is DigitalIoSetClockEnabledRequest e)return [new(":SOUR:MOD:CLOC:STAT "+(e.Enabled?"ON":"OFF")+","+suffix),Exact(":SOUR:MOD:CLOC:STAT? "+suffix,e.Enabled?1:0)];
                return [new(":SOUR:MOD:CLOC:STAT? "+suffix,body=>body switch {"0"=>new CatalogReply.State(false),"1"=>new CatalogReply.State(true),_=>throw Parse()})];
            }
            var channel=request switch{SwitchCloseChannelRequest p=>p.Channel,SwitchOpenChannelRequest p=>p.Channel,SwitchChannelIsClosedRequest p=>p.Channel,_=>0u};
            if(request is SwitchCloseChannelRequest or SwitchOpenChannelRequest or SwitchChannelIsClosedRequest)
            {
                if(!_switches.TryGetValue(channel,out var address))throw Error(DriverErrorKind.InvalidArgument,"Unbound switch channel");
                var text=address.ToString(CultureInfo.InvariantCulture);
                return[request switch{SwitchCloseChannelRequest=>new MessageStep(":ROUT:CLOS (@"+text+")"),SwitchOpenChannelRequest=>new MessageStep(":ROUT:OPEN (@"+text+")"),_=>Query(":ROUT:CLOS?",address,b=>b switch{"0"=>new CatalogReply.State(false),"1"=>new CatalogReply.State(true),_=>throw Parse()})}];
            }
            if(request is not(DigitalIoReadByteRequest or DigitalIoWriteByteRequest))throw Error(DriverErrorKind.UnsupportedOperation,"Operation outside mainframe subset");
            var read=request is DigitalIoReadByteRequest;var port=request is DigitalIoReadByteRequest input?input.Port:((DigitalIoWriteByteRequest)request).Port;
            if(!_ports.TryGetValue(port,out var selected))throw Error(DriverErrorKind.InvalidArgument,"Unbound digital port");
            if(read!=(selected.Direction==Hp34980Direction.Input))throw Error(DriverErrorKind.InvalidArgument,"Operation unavailable for this frozen port direction");
            if(request is DigitalIoWriteByteRequest output&&output.Value>255)throw Error(DriverErrorKind.InvalidArgument,"Byte must be0..255");
            var a=selected.Address;var b=(ushort)(a/1000*1000+(a%1000<200?101:201));var steps=new List<MessageStep>();
            for(ushort p=b;p<b+4;p++)steps.Add(Query(":CONF:DIG:WIDT?",p,s=>Token(s,"1","2","4")));
            steps.AddRange([
                Query(":CONF:DIG:DIR?",a,s=>Token(s,read?"INP":"OUTP","INP","OUTP")),
                Query(":CONF:DIG:POL?",a,s=>Token(s,"NORM","INV")),
                Query(":CONF:DIG:HAND:STAT?",b,s=>Token(s,"HIMP","OFF","ON")),
                Query(":SENS:DIG:MEM:ENAB?",b,s=>Token(s,"0","1")),
                Query(":SOUR:DIG:MEM:ENAB?",b,s=>Token(s,"0","1"))]);
            if(read)
            {
                steps.Add(Query(":SENS:DIG:THR?",a,s=>{if(QualifiedScpiFactory.Bounded(s)!=2.5)throw Device();return null;}));
                steps.Add(new(":SENS:DIG:DATA:BYTE? DEC,(@"+a.ToString(CultureInfo.InvariantCulture)+")",s=>{
                    if(s.Any(c=>!char.IsAsciiDigit(c))||!uint.TryParse(s,NumberStyles.None,CultureInfo.InvariantCulture,out var value)||value>255)throw Parse();
                    return new CatalogReply.Count(value);
                }));
            }
            else
            {
                steps.Add(Query(":SOUR:DIG:DRIV?",a,s=>Token(s,"ACT","OCOL")));
                steps.Add(Query(":SOUR:DIG:LEV?",a,s=>{if(QualifiedScpiFactory.Bounded(s)!=3.3)throw Device();return null;}));
                var value=((DigitalIoWriteByteRequest)request).Value;
                steps.Add(new(":SOUR:DIG:DATA:BYTE "+value.ToString(CultureInfo.InvariantCulture)+",(@"+a.ToString(CultureInfo.InvariantCulture)+")"));
            }
            return steps;
        }
    }
}
