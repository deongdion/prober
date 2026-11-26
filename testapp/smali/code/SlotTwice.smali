# An enum whose <clinit> stores a slot of the array of its constants twice: still the
# array of them, each slot stored (not done at the second store).
.class public final enum Lt/smali/SlotTwice;
.super Ljava/lang/Enum;

.field public static final enum A:Lt/smali/SlotTwice;
.field public static final enum B:Lt/smali/SlotTwice;
.field private static final synthetic $VALUES:[Lt/smali/SlotTwice;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/SlotTwice;
    const-string v1, "A"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/SlotTwice;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/SlotTwice;->A:Lt/smali/SlotTwice;
    new-instance v0, Lt/smali/SlotTwice;
    const-string v1, "B"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/SlotTwice;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/SlotTwice;->B:Lt/smali/SlotTwice;
    const/4 v0, 2
    new-array v0, v0, [Lt/smali/SlotTwice;
    sget-object v1, Lt/smali/SlotTwice;->A:Lt/smali/SlotTwice;
    const/4 v2, 0
    aput-object v1, v0, v2
    aput-object v1, v0, v2
    sget-object v1, Lt/smali/SlotTwice;->B:Lt/smali/SlotTwice;
    const/4 v2, 1
    aput-object v1, v0, v2
    sput-object v0, Lt/smali/SlotTwice;->$VALUES:[Lt/smali/SlotTwice;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/SlotTwice;
    .registers 1
    sget-object v0, Lt/smali/SlotTwice;->$VALUES:[Lt/smali/SlotTwice;
    invoke-virtual {v0}, [Lt/smali/SlotTwice;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/SlotTwice;
    return-object v0
.end method
