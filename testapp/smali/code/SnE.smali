# An enum constant's body throwing a checked exception it does not declare: left, as the
# body cannot hold the helper.
.class public abstract enum Lt/smali/SnE;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/SnE;
.field private static final synthetic $VALUES:[Lt/smali/SnE;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/SnE$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/SnE$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/SnE;->ONE:Lt/smali/SnE;
    filled-new-array {v0}, [Lt/smali/SnE;
    move-result-object v0
    sput-object v0, Lt/smali/SnE;->$VALUES:[Lt/smali/SnE;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/SnE$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/SnE;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/SnE;
    .registers 1
    sget-object v0, Lt/smali/SnE;->$VALUES:[Lt/smali/SnE;
    invoke-virtual {v0}, [Lt/smali/SnE;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/SnE;
    return-object v0
.end method

.method public abstract boom(Ljava/lang/Throwable;)V
.end method
