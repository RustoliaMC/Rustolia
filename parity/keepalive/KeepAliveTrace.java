import io.papermc.paper.util.KeepAlive;
import it.unimi.dsi.fastutil.longs.LongArrayList;

public final class KeepAliveTrace {
    private final KeepAlive keepAlive = new KeepAlive();
    private final LongArrayList keepAlives = new LongArrayList();
    private final boolean alternative;
    private boolean keepAlivePending;
    private int latency;
    private long time;
    private long sent = -1;
    private boolean disconnected;
    private static final int KEEPALIVE_LIMIT = 30000;
    private static final int TIMEOUT_DISCONNECTION_MESSAGE = 0;
    private static final KeepAliveTrace LOGGER = new KeepAliveTrace(false);
    record ClientboundKeepAlivePacket(long getId) {}
    record ServerboundKeepAlivePacket(long getId) {}
    private KeepAliveTrace(boolean alternative) {
        this.alternative = alternative;
        keepAlive.lastKeepAliveTx = 0;
    }
    private boolean checkIfClosed(long now) { return true; }
    private void send(ClientboundKeepAlivePacket packet) { sent = packet.getId(); }
    private void info(String text, Object... args) {}
    private KeepAliveTrace playerProfile() {return this;}
    private String name() {return "Trace";}
    private void disconnectAsync(int why, int cause) {disconnected=true;}
    private void disconnect(int why, int cause) {disconnected=true;}
    // LISTENER_METHODS
    private void event(long now, long reply) {
        time = now;
        sent = -1;
        if (reply < 0) keepConnectionAlive();
        else handleKeepAlive(new ServerboundKeepAlivePacket(reply));
        System.out.printf("TRACE %b %d %d %d %d %d %b%n", alternative,now,reply,sent,latency,
            keepAlive.pingCalculator1m.getAvgLatencyMS(),disconnected);
    }
    public static void main(String[] args) {
        for (boolean alt : new boolean[]{false,true}) {
            KeepAliveTrace f = new KeepAliveTrace(alt);
            f.event(999999999,-1);
            for (long n=1;n<=70;n++) {
                f.event(n*1000000000L,-1);
                f.event(n*1000000000L+((n*13)%105)*1000000L+917733,n*1000L);
            }
            f.event(71000000000L,-1);
            f.event(72000000000L,-1);
            f.event(72044000000L,72000L);
            if(alt) f.event(72077123000L,71000L);
            f = new KeepAliveTrace(alt);
            f.event(1000000000L,-1);
            f.event(1000000001L,999L);
            f = new KeepAliveTrace(alt);
            for(long n=1;n<=31;n++) f.event(n*1000000000L,-1);
            if(!alt) f.event(31000000001L,-1);
        }
    }
}
