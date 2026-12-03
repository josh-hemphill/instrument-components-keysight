using System.Globalization;
namespace InstrumentComponents.Drivers.Keysight;
/// <summary>Physical slot/local notation. Logical aliases are supplied separately at binding.</summary>
public readonly record struct Hp34980Address
{
    public byte Slot {get;}
    public ushort Local {get;}
    public uint Native=>(uint)(1000*Slot+Local);
    private Hp34980Address(byte slot,ushort local){Slot=slot;Local=local;}
    private static DriverException Bad()=>new(DriverErrorKind.InvalidArgument,"Require slot1..8 and local1..999");
    public static Hp34980Address FromSlot(byte slot,ushort local)=>slot is >=1 and <=8 && local is >=1 and <=999?new(slot,local):throw Bad();
    public static Hp34980Address FromNative(uint address)=>address<=8999?FromSlot((byte)(address/1000),(ushort)(address%1000)):throw Bad();
    /// <summary>The manual's s is a placeholder. Supply its slot explicitly; no s is sent on wire.</summary>
    public static Hp34980Address FromSlotNotation(byte slot,string local)
    {
        if(local is null||local.Length is <2 or >4||local[0] is not('s' or 'S')||local.AsSpan(1).IndexOfAnyExceptInRange('0','9')>=0||!ushort.TryParse(local.AsSpan(1),NumberStyles.None,CultureInfo.InvariantCulture,out var number))throw Bad();
        return FromSlot(slot,number);
    }
    public Hp34980SwitchChannel Switch(Hp34980Module module,uint? logicalChannel=null)
    {FromSlot(Slot,Local);return new(logicalChannel??Native,Slot,Local,module);}
}
