import ca.spottedleaf.moonrise.patches.collisions.CollisionUtil;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;

public final class CollisionTrace {
    private static void append(StringBuilder line, double... values) {
        for(double v:values) line.append(" ").append(Long.toHexString(Double.doubleToRawLongBits(v)));
    }
    private static void box(StringBuilder line,AABB b) {
        append(line,b.minX,b.minY,b.minZ,b.maxX,b.maxY,b.maxZ);
    }
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var steps=Entity.class.getDeclaredMethod("calculateStepHeights", AABB.class,List.class,List.class,float.class,float.class);
        steps.setAccessible(true);
        var random=new Random(777);
        for(int i=0;i<1024;i++) {
            var start=new AABB(-0.3F,(i%4)*0.125,-0.3F,0.3F,1.8F+(i%4)*0.125,0.3F);
            var colliders=new ArrayList<AABB>();
            for(int j=0;j<8;j++) {
                double x=(random.nextInt(9)-4)*0.25;
                double y=(random.nextInt(15)-5)*0.25;
                double z=(random.nextInt(9)-4)*0.25;
                if(j==0) x=start.maxX + (i%5-2)*0.75E-7;
                colliders.add(new AABB(x,y,z,x+0.5,y+0.5,z+0.5));
            }
            var requested=new Vec3((random.nextInt(9)-4)*0.25,(random.nextInt(5)-2)*0.25,(random.nextInt(9)-4)*0.25);
            var result=CollisionUtil.performAABBCollisions(requested,start,colliders);
            float[] candidates=(float[])steps.invoke(null,start,List.of(),colliders,0.6F,(float)result.y);
            var line=new StringBuilder("TRACE");
            box(line,start);
            for(AABB b:colliders) box(line,b);
            append(line,requested.x,requested.y,requested.z,result.x,result.y,result.z);
            for(float v:candidates) append(line,v);
            Bootstrap.realStdoutPrintln(line.toString());
        }
    }
}
