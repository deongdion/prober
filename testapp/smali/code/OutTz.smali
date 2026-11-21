# A subclass of Ty with a field named as Ty's of another type, reading Ty's through its name.
.class Lt/smali/Out$Tz;
.super Lt/smali/Out$Ty;

.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Out;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x0
    name = "Tz"
.end annotation

.field synthetic this$0:Ljava/lang/Object;

.method constructor <init>(Lt/smali/Out;)V
    .registers 2
    invoke-direct {p0, p1}, Lt/smali/Out$Ty;-><init>(Lt/smali/Out;)V
    return-void
.end method

.method get()Ljava/lang/Object;
    .registers 2
    iget-object v0, p0, Lt/smali/Out$Tz;->this$0:Lt/smali/Out;
    return-object v0
.end method
