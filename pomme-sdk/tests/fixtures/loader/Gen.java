
import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.objects.Object2IntLinkedOpenHashMap;
import it.unimi.dsi.fastutil.objects.Object2IntMap;
import java.util.*;
import net.fabricmc.fabric.api.event.registry.RegistryAttribute;
import net.fabricmc.fabric.impl.registry.sync.packet.RegistrySyncPayload;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.resources.Identifier;

public class Gen {
  static Identifier id(String s) { return Identifier.parse(s); }
  static Object2IntMap<Identifier> map(Object... kv) {
    Object2IntMap<Identifier> m = new Object2IntLinkedOpenHashMap<>();
    for (int i = 0; i < kv.length; i += 2) m.put(id((String) kv[i]), (Integer) kv[i + 1]);
    return m;
  }
  static String hex(FriendlyByteBuf b) {
    byte[] a = new byte[b.readableBytes()];
    b.getBytes(b.readerIndex(), a);
    StringBuilder s = new StringBuilder();
    for (byte x : a) s.append(String.format("%02x", x));
    return s.toString();
  }
  static Map<Identifier, Object2IntMap<Identifier>> registries() {
    Map<Identifier, Object2IntMap<Identifier>> r = new LinkedHashMap<>();
    r.put(id("minecraft:block"), map("minecraft:air", 0, "minecraft:stone", 1, "minecraft:granite", 2,
        "gems:ruby_block", 3, "pipes:pipe", 4, "pipes:rotor", 5, "minecraft:dirt", 6));
    r.put(id("minecraft:item"), map("minecraft:air", 0, "minecraft:stone", 1, "minecraft:stick", 2,
        "gems:ruby", 3, "gems:ruby_block", 4, "pipes:pipe", 5));
    r.put(id("minecraft:menu"), map("minecraft:generic_9x1", 0, "minecraft:furnace", 1, "gems:crusher", 2));
    r.put(id("gems:kind"), map("gems:ruby", 0));
    return r;
  }
  public static void main(String[] args) {
    Map<Identifier, Object2IntMap<Identifier>> regs = registries();
    Map<Identifier, EnumSet<RegistryAttribute>> attrs = new LinkedHashMap<>();
    for (Identifier k : regs.keySet()) attrs.put(k, EnumSet.noneOf(RegistryAttribute.class));
    attrs.put(id("minecraft:menu"), EnumSet.of(RegistryAttribute.OPTIONAL));
    FriendlyByteBuf buf = new FriendlyByteBuf(Unpooled.buffer());
    RegistrySyncPayload.CODEC.encode(buf, new RegistrySyncPayload(regs, attrs));
    System.out.println("fabric_sync " + hex(buf));

    FriendlyByteBuf legacy = new FriendlyByteBuf(Unpooled.buffer());
    Map<String, List<Identifier>> regGroups = new LinkedHashMap<>();
    for (Identifier k : regs.keySet()) regGroups.computeIfAbsent(k.getNamespace(), x -> new ArrayList<>()).add(k);
    legacy.writeVarInt(regGroups.size());
    for (var e : regGroups.entrySet()) {
      legacy.writeUtf(e.getKey().equals("minecraft") ? "" : e.getKey());
      legacy.writeVarInt(e.getValue().size());
      for (Identifier regId : e.getValue()) {
        legacy.writeUtf(regId.getPath());
        Object2IntMap<Identifier> idMap = regs.get(regId);
        Map<String, List<Object2IntMap.Entry<Identifier>>> groups = new LinkedHashMap<>();
        for (var en : idMap.object2IntEntrySet()) groups.computeIfAbsent(en.getKey().getNamespace(), x -> new ArrayList<>()).add(en);
        legacy.writeVarInt(groups.size());
        int last = 0;
        for (var g : groups.entrySet()) {
          List<Object2IntMap.Entry<Identifier>> pairs = g.getValue();
          pairs.sort(Comparator.comparingInt(Object2IntMap.Entry::getIntValue));
          List<List<Object2IntMap.Entry<Identifier>>> bulks = new ArrayList<>();
          List<Object2IntMap.Entry<Identifier>> cur = new ArrayList<>();
          for (var p : pairs) {
            if (!cur.isEmpty() && cur.get(cur.size() - 1).getIntValue() + 1 != p.getIntValue()) { bulks.add(cur); cur = new ArrayList<>(); }
            cur.add(p);
          }
          bulks.add(cur);
          legacy.writeUtf(g.getKey().equals("minecraft") ? "" : g.getKey());
          legacy.writeVarInt(bulks.size());
          for (var bulk : bulks) {
            legacy.writeVarInt(bulk.get(0).getIntValue() - last);
            legacy.writeVarInt(bulk.size());
            for (var p : bulk) { legacy.writeUtf(p.getKey().getPath()); last = p.getIntValue(); }
          }
        }
      }
    }
    System.out.println("fabric_direct_legacy " + hex(legacy));

    FriendlyByteBuf start = new FriendlyByteBuf(Unpooled.buffer());
    List<Identifier> list = List.of(id("minecraft:block"), id("minecraft:item"), id("minecraft:menu"));
    start.writeVarInt(list.size());
    for (Identifier i : list) start.writeIdentifier(i);
    System.out.println("neoforge_start " + hex(start));

    for (String name : new String[] {"block", "item", "menu"}) {
      FriendlyByteBuf f = new FriendlyByteBuf(Unpooled.buffer());
      f.writeIdentifier(id("minecraft:" + name));
      TreeMap<Integer, Identifier> ids = new TreeMap<>();
      for (var en : regs.get(id("minecraft:" + name)).object2IntEntrySet()) ids.put(en.getIntValue(), en.getKey());
      f.writeVarInt(ids.size());
      for (var en : ids.entrySet()) { f.writeVarInt(en.getKey()); f.writeIdentifier(en.getValue()); }
      TreeMap<Identifier, Identifier> aliases = new TreeMap<>();
      if (name.equals("block")) aliases.put(id("gems:old_ruby_block"), id("gems:ruby_block"));
      f.writeVarInt(aliases.size());
      for (var en : aliases.entrySet()) { f.writeIdentifier(en.getKey()); f.writeIdentifier(en.getValue()); }
      System.out.println("neoforge_frozen_" + name + " " + hex(f));
    }
  }
}
