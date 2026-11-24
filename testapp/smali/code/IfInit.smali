# An interface whose static block sets its fields (Java allows none there): the block in
# a nested class, each field initialized from it; a field it does not set left alone.
.class public interface abstract Lt/smali/IfInit;
.super Ljava/lang/Object;
.field public static final D:Ljava/lang/String;
.field public static final N:Ljava/lang/Object;
.field public static final K:I = 0x7
.method static constructor <clinit>()V
    .registers 3
    const-string v0, "a$b"
    const/16 v1, 0x24
    const/16 v2, 0x2e
    invoke-virtual {v0, v1, v2}, Ljava/lang/String;->replace(CC)Ljava/lang/String;
    move-result-object v0
    sput-object v0, Lt/smali/IfInit;->D:Ljava/lang/String;
    sget-object v0, Lt/smali/IfInit;->D:Ljava/lang/String;
    sput-object v0, Lt/smali/IfInit;->N:Ljava/lang/Object;
    return-void
.end method
.method public abstract f()V
.end method
