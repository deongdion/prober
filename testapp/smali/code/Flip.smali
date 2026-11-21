# A wide pair written over a left-out register, then read: restored.
.class public final enum Lt/smali/Flip;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Flip;
.field private static final synthetic $VALUES:[Lt/smali/Flip;
.field public static LAST:Ljava/lang/Object;
.field public static BITS:J
.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Flip;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Flip;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Flip;->ONE:Lt/smali/Flip;
    filled-new-array {v0}, [Lt/smali/Flip;
    move-result-object v0
    sput-object v0, Lt/smali/Flip;->$VALUES:[Lt/smali/Flip;
    const-wide/16 v2, 5
    not-long v0, v2
    sput-wide v0, Lt/smali/Flip;->BITS:J

    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Flip;
    .registers 1
    sget-object v0, Lt/smali/Flip;->$VALUES:[Lt/smali/Flip;
    invoke-virtual {v0}, [Lt/smali/Flip;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Flip;
    return-object v0
.end method
